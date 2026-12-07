//! Native MediaFire client, because rclone has no MediaFire backend.
//!
//! Uses MediaFire's documented Core API v1.5 with Session Token v2. The
//! application id comes from MediaFire's own SDK samples, which does not need
//! an API secret. Session Token v2 lasts about two years, but its signature key
//! changes whenever a response says `new_key=yes`, so callers must keep saving
//! the session after every call.

use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

use md5::Md5;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha1::{Digest, Sha1};

use crate::error::{AppError, Result};

const HOST: &str = "https://www.mediafire.com";
const API: &str = "1.5";
const APP_ID: &str = "42511";
const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub session_token: String,
    pub secret_key: i64,
    pub time: String,
    pub email: String,
}

#[derive(Debug)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: i64,
    pub modified: String,
}

#[derive(Debug)]
pub struct Hit {
    pub name: String,
    pub size: i64,
}

pub struct Client {
    agent: ureq::Agent,
    session: Session,
}

impl Client {
    pub fn new(session: Session) -> Client {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(30))
            .timeout_read(Duration::from_secs(300))
            .timeout_write(Duration::from_secs(300))
            .build();
        Client { agent, session }
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    /// Exchanges an email and password for a Session Token 2.
    pub fn login(email: &str, password: &str) -> Result<Session> {
        let signature = sha1_hex(&format!("{email}{password}{APP_ID}"));
        let query = format!(
            "application_id={APP_ID}&email={}&password={}&signature={signature}&token_version=2&response_format=json",
            encode(email),
            encode(password)
        );
        let url = format!("{HOST}/api/{API}/user/get_session_token.php?{query}");
        let root = read(
            ureq::get(&url)
                .set("User-Agent", USER_AGENT)
                .call(),
        )?;

        if root.get("result").and_then(Value::as_str) != Some("Success") {
            return Err(failure(&root));
        }

        let node = root.get("session_token");
        let token = match node {
            Some(Value::Object(map)) => map.get("session_token").cloned(),
            _ => node.cloned(),
        };
        let token = token.and_then(|value| value.as_str().map(str::to_string));
        let secret = match node {
            Some(Value::Object(map)) => number(map.get("secret_key")),
            _ => number(root.get("secret_key")),
        };
        let time = match node {
            Some(Value::Object(map)) => map.get("time").and_then(Value::as_str),
            _ => root.get("time").and_then(Value::as_str),
        };

        match (token, secret, time) {
            (Some(session_token), Some(secret_key), Some(time)) if !session_token.is_empty() => {
                Ok(Session {
                    session_token,
                    secret_key,
                    time: time.to_string(),
                    email: email.to_string(),
                })
            }
            _ => Err(AppError::from(
                "MediaFire signed in but did not return a usable session.",
            )),
        }
    }

    /// Signs and runs one API call, then stores any rotated signature key.
    fn call(&mut self, path: &str, params: &[(&str, String)]) -> Result<Value> {
        let (query, signature) = self.sign(path, params);
        let url = format!("{HOST}/api/{API}/{path}?{query}&signature={signature}");
        let root = read(
            self.agent
                .get(&url)
                .set("User-Agent", USER_AGENT)
                .call(),
        )?;
        self.finish(&root)?;
        Ok(root)
    }

    fn sign(&self, path: &str, params: &[(&str, String)]) -> (String, String) {
        let mut pairs: Vec<(String, String)> = params
            .iter()
            .map(|(key, value)| ((*key).to_string(), value.clone()))
            .collect();
        pairs.push(("session_token".into(), self.session.session_token.clone()));
        pairs.push(("response_format".into(), "json".into()));
        pairs.sort_by(|left, right| left.0.cmp(&right.0));
        let query = pairs
            .iter()
            .map(|(key, value)| format!("{}={}", encode(key), encode(value)))
            .collect::<Vec<_>>()
            .join("&");
        let uri = format!("/api/{API}/{path}?{query}");
        let payload = format!("{}{}{uri}", self.session.secret_key.rem_euclid(256), self.session.time);
        (query.clone(), md5_hex(&payload))
    }

    fn finish(&mut self, root: &Value) -> Result<()> {
        if root.get("new_key").and_then(Value::as_str) == Some("yes") {
            self.session.secret_key = (self.session.secret_key * 16807) % 2_147_483_647;
        }
        if root.get("result").and_then(Value::as_str) == Some("Success") {
            Ok(())
        } else {
            Err(failure(root))
        }
    }
}

fn read(outcome: std::result::Result<ureq::Response, ureq::Error>) -> Result<Value> {
    let response = match outcome {
        Ok(response) => response,
        Err(ureq::Error::Status(_, response)) => response,
        Err(ureq::Error::Transport(error)) => return Err(transport("MediaFire", ureq::Error::Transport(error))),
    };
    let text = response
        .into_string()
        .map_err(|_| AppError::from("MediaFire returned an unreadable response."))?;
    let value: Value = serde_json::from_str(text.trim())
        .map_err(|_| AppError::from("MediaFire returned an unreadable response."))?;
    Ok(value.get("response").cloned().unwrap_or(value))
}

fn transport(provider: &str, error: ureq::Error) -> AppError {
    let message = error.to_string().to_ascii_lowercase();
    if message.contains("timed out") || message.contains("timeout") {
        AppError::from("MediaFire timed out. Try again.")
    } else {
        AppError(format!("Could not reach {provider}. Check your connection and try again."))
    }
}

fn failure(root: &Value) -> AppError {
    let code = number(root.get("error"));
    let message = match code {
        Some(107 | 108) => "MediaFire rejected that email and password.",
        Some(105 | 127 | 215) => "The MediaFire session expired. Connect the account again.",
        Some(114) => "MediaFire denied access to that folder.",
        Some(112 | 113 | 259 | 260) => "That folder no longer exists on MediaFire.",
        Some(261) => "MediaFire is limiting requests. Try again in a few minutes.",
        Some(130 | 162 | 881) => "The MediaFire account is out of storage space.",
        _ => "MediaFire did not complete the request.",
    };
    AppError::from(message)
}

fn number(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
}

fn string_at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut node = value;
    for part in path {
        node = node.get(*part)?;
    }
    node.as_str()
}

/// application/x-www-form-urlencoded, matching the query the signature covers.
fn encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn sha1_hex(input: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(input.as_bytes());
    hex(&hasher.finalize())
}

fn md5_hex(input: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(input.as_bytes());
    hex(&hasher.finalize())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Client {
    /// Resolves an absolute folder path to its folder key, walking the root case.
    fn folder_key(&mut self, path: &str) -> Result<String> {
        if path.is_empty() {
            return Ok("myfiles".to_string());
        }
        let root = self.call(
            "folder/get_info.php",
            &[("folder_path", path.to_string()), ("details", "no".into())],
        )?;
        string_at(&root, &["folder_info", "folderkey"])
            .map(str::to_string)
            .ok_or_else(|| AppError::from("That folder no longer exists on MediaFire."))
    }

    pub fn list(&mut self, path: &str) -> Result<Vec<Entry>> {
        let key = self.folder_key(path)?;
        let mut entries = Vec::new();

        for kind in ["folders", "files"] {
            let mut chunk = 1;
            loop {
                let root = self.call(
                    "folder/get_content.php",
                    &[
                        ("folder_key", key.clone()),
                        ("content_type", kind.to_string()),
                        ("chunk", chunk.to_string()),
                        ("chunk_size", "1000".into()),
                    ],
                )?;
                let content = root.get("folder_content");
                let items = content.and_then(|value| value.get(kind));
                if let Some(items) = items.and_then(Value::as_array) {
                    for item in items {
                        let name = item
                            .get(if kind == "folders" { "name" } else { "filename" })
                            .and_then(Value::as_str);
                        let Some(name) = name else { continue };
                        entries.push(Entry {
                            name: name.to_string(),
                            is_dir: kind == "folders",
                            size: number(item.get("size")).unwrap_or(0),
                            modified: item
                                .get("created_utc")
                                .or_else(|| item.get("created"))
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                        });
                    }
                }
                let more = content
                    .and_then(|value| value.get("more_chunks"))
                    .and_then(Value::as_str);
                // shortcut: stop at 20k entries; raise if huge MediaFire folders become common.
                if more != Some("yes") || chunk >= 20 {
                    break;
                }
                chunk += 1;
            }
        }

        entries.sort_by(|left, right| {
            right
                .is_dir
                .cmp(&left.is_dir)
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        });
        Ok(entries)
    }

    /// Finds a file by its display path and returns its direct download link.
    pub fn download_url(&mut self, path: &str) -> Result<String> {
        let (parent, name) = split_path(path);
        let key = self.folder_key(parent)?;
        let mut chunk = 1;
        loop {
            let root = self.call(
                "folder/get_content.php",
                &[
                    ("folder_key", key.clone()),
                    ("content_type", "files".into()),
                    ("chunk", chunk.to_string()),
                    ("chunk_size", "1000".into()),
                ],
            )?;
            let content = root.get("folder_content");
            if let Some(items) = content.and_then(|value| value.get("files")).and_then(Value::as_array) {
                for item in items {
                    if item.get("filename").and_then(Value::as_str) != Some(name) {
                        continue;
                    }
                    let quickkey = item.get("quickkey").and_then(Value::as_str).ok_or_else(|| {
                        AppError::from("MediaFire did not return a link for that file.")
                    })?;
                    let links = self.call(
                        "file/get_links.php",
                        &[("quick_key", quickkey.to_string())],
                    )?;
                    let url = string_at(&links, &["links", "normal_download"])
                        .or_else(|| string_at(&links, &["normal_download"]))
                        .ok_or_else(|| AppError::from("MediaFire did not return a download link."))?;
                    return Ok(url.to_string());
                }
            }
            let more = content
                .and_then(|value| value.get("more_chunks"))
                .and_then(Value::as_str);
            if more != Some("yes") || chunk >= 20 {
                break;
            }
            chunk += 1;
        }
        Err(AppError::from("That file no longer exists on MediaFire."))
    }

    pub fn download_to(&self, url: &str, destination: &Path) -> Result<()> {
        let response = self
            .agent
            .get(url)
            .set("User-Agent", USER_AGENT)
            .call()
            .map_err(|error| transport("MediaFire", error))?;
        let mut reader = response.into_reader();
        let mut file = std::fs::File::create(destination)?;
        std::io::copy(&mut reader, &mut file)?;
        Ok(())
    }

    pub fn search(&mut self, text: &str) -> Result<Vec<Hit>> {
        if text.chars().count() < 3 {
            return Err(AppError::from(
                "MediaFire needs at least 3 characters to search.",
            ));
        }
        let root = self.call(
            "folder/search.php",
            &[
                ("search_text", text.to_string()),
                ("search_all", "yes".into()),
                ("device_id", "-1".into()),
            ],
        )?;
        let mut hits = Vec::new();
        if let Some(results) = root.get("results").and_then(Value::as_array) {
            for item in results {
                if item.get("type").and_then(Value::as_str) != Some("file") {
                    continue;
                }
                let Some(name) = item
                    .get("filename")
                    .or_else(|| item.get("name"))
                    .and_then(Value::as_str)
                else {
                    continue;
                };
                hits.push(Hit {
                    name: name.to_string(),
                    size: number(item.get("size")).unwrap_or(0),
                });
                if hits.len() >= 100 {
                    break;
                }
            }
        }
        Ok(hits)
    }

    /// Uploads one file into an absolute folder path, then waits for MediaFire
    /// to finish processing it.
    pub fn upload(&mut self, folder: &str, source: &Path, name: &str) -> Result<()> {
        let folder_key = self.folder_key(folder)?;
        let size = std::fs::metadata(source)?.len();
        let boundary = format!("----LocalDrive{}", self.session.secret_key.rem_euclid(1_000_000_000));
        let head = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\nContent-Type: application/octet-stream\r\n\r\n",
            name.replace('"', "_")
        );
        let tail = format!("\r\n--{boundary}--\r\n");
        let total = head.len() as u64 + size + tail.len() as u64;

        let (query, signature) = self.sign(
            "upload/simple.php",
            &[
                ("folder_key", folder_key),
                ("action_on_duplicate", "keep".into()),
            ],
        );
        let url = format!("{HOST}/api/{API}/upload/simple.php?{query}&signature={signature}");
        let body = std::io::Cursor::new(head.into_bytes())
            .chain(std::fs::File::open(source)?)
            .chain(std::io::Cursor::new(tail.into_bytes()));

        let root = read(
            self.agent
                .post(&url)
                .set("User-Agent", USER_AGENT)
                .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
                .set("x-filesize", &size.to_string())
                .set("Content-Length", &total.to_string())
                .send(body),
        )?;
        self.finish(&root)?;

        let key = string_at(&root, &["doupload", "key"])
            .ok_or_else(|| AppError::from("MediaFire did not accept the upload."))?
            .to_string();
        self.poll(&key)
    }

    fn poll(&mut self, key: &str) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(180);
        loop {
            let root = self.call("upload/poll_upload.php", &[("key", key.to_string())])?;
            let upload = root
                .get("doupload")
                .or_else(|| root.get("douploads").and_then(|value| value.get(0)))
                .cloned()
                .unwrap_or(Value::Null);
            let status = number(upload.get("status"));
            let file_error = number(upload.get("fileerror"));
            if let Some(code) = file_error {
                let message = match code {
                    13 => "A file with that name already exists in the folder.",
                    15 => "The MediaFire account is out of storage space.",
                    _ => "MediaFire could not finish processing that upload.",
                };
                return Err(AppError::from(message));
            }
            if status == Some(99) {
                return match upload.get("quickkey").and_then(Value::as_str) {
                    Some(quickkey) if !quickkey.is_empty() => Ok(()),
                    _ => Err(AppError::from("MediaFire finished the upload without a file.")),
                };
            }
            if Instant::now() >= deadline {
                return Err(AppError::from("MediaFire took too long to process the upload."));
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }
}

fn split_path(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some((parent, name)) => (parent, name),
        None => ("", path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_cover_the_sent_query() {
        let session = Session {
            session_token: "token".into(),
            secret_key: 9316931,
            time: "1359061000.8125".into(),
            email: "a@b.c".into(),
        };
        let client = Client::new(session);
        let (query, signature) = client.sign("user/get_info.php", &[]);
        assert_eq!(query, "response_format=json&session_token=token");
        assert_eq!(
            signature,
            md5_hex("671359061000.8125/api/1.5/user/get_info.php?response_format=json&session_token=token")
        );
    }

    #[test]
    fn keys_rotate_by_the_documented_formula() {
        let session = Session {
            session_token: "token".into(),
            secret_key: 9316931,
            time: "0".into(),
            email: "a@b.c".into(),
        };
        let mut client = Client::new(session);
        client
            .finish(&serde_json::json!({ "result": "Success", "new_key": "yes" }))
            .unwrap();
        assert_eq!(client.session().secret_key, 1970836733);
    }

    #[test]
    fn paths_split_into_parent_and_name() {
        assert_eq!(split_path("a/b/c.txt"), ("a/b", "c.txt"));
        assert_eq!(split_path("c.txt"), ("", "c.txt"));
    }

    #[test]
    fn query_values_are_escaped() {
        assert_eq!(encode("a b+c"), "a%20b%2Bc");
        assert_eq!(encode("safe-._~"), "safe-._~");
    }
}
