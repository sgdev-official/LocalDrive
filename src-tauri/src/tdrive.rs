//! T-Drive: a virtual folder tree backed by a Telegram bot chat.
//!
//! Every file is split into 256 KB chunks, each chunk encrypted with
//! XChaCha20-Poly1305 before it is sent to the chat as a document. A compact
//! binary record per file lives in SQLite (WAL, small cache) so the whole index
//! never needs to sit in RAM. The same records are uploaded as a pinned
//! manifest document, which lets a lost local index be rebuilt from Telegram.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::RngCore;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, Result};

const API: &str = "https://api.telegram.org";
const CHUNK: usize = 256 * 1024;
const FORMAT: u8 = 1;
const NONCE: usize = 24;
const USER_AGENT: &str = "LocalDrive/0.6";

pub const FLAG_KEEP: u16 = 0x0001;
pub const FLAG_ENCRYPTED: u16 = 0x0002;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub bot_token: String,
    pub chat_id: String,
    /// base64 of the 32-byte XChaCha20-Poly1305 key.
    pub key: String,
}

pub fn new_key() -> String {
    let mut key = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut key);
    STANDARD.encode(key)
}

#[derive(Clone, Debug)]
pub struct Chunk {
    pub message_id: u32,
    pub file_id: String,
    pub nonce: [u8; NONCE],
}

#[derive(Clone, Debug)]
pub struct Record {
    pub path: String,
    pub flags: u16,
    pub size: u64,
    pub mtime: u64,
    pub chunks: Vec<Chunk>,
}

/// Lower-case every path before it is stored, compared or used as AEAD data.
pub fn normalize_path(input: &str) -> String {
    input.replace('\\', "/").trim_matches('/').to_lowercase()
}

pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn epoch(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn db(error: rusqlite::Error) -> AppError {
    AppError(format!("T-Drive index error: {error}"))
}

// ---------------------------------------------------------------- index

pub struct Index {
    conn: Connection,
    path: PathBuf,
}

impl Index {
    pub fn open(path: &Path) -> Result<Index> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path).map_err(db)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA cache_size=-2000;
             PRAGMA temp_store=FILE;
             PRAGMA busy_timeout=5000;
             CREATE TABLE IF NOT EXISTS files(
                path TEXT PRIMARY KEY,
                flags INTEGER NOT NULL,
                size INTEGER NOT NULL,
                mtime INTEGER NOT NULL,
                message_id INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS chunks(
                path TEXT NOT NULL,
                idx INTEGER NOT NULL,
                message_id INTEGER NOT NULL,
                file_id TEXT NOT NULL,
                nonce BLOB NOT NULL,
                PRIMARY KEY(path, idx)
             );
             CREATE TABLE IF NOT EXISTS meta(
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
             );",
        )
        .map_err(db)?;
        Ok(Index {
            conn,
            path: path.to_path_buf(),
        })
    }

    pub fn temp_manifest(&self) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        self.path
            .with_extension(format!("{}-{nanos}.manifest", std::process::id()))
    }

    pub fn remove(&self, path: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM chunks WHERE path = ?1", params![path])
            .map_err(db)?;
        self.conn
            .execute("DELETE FROM files WHERE path = ?1", params![path])
            .map_err(db)?;
        Ok(())
    }

    pub fn paths(&self) -> Result<Vec<String>> {
        let mut statement = self
            .conn
            .prepare("SELECT path FROM files ORDER BY path")
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(db)?;
        collect(rows)
    }

    pub fn insert(&self, record: &Record) -> Result<()> {
        insert_into(&self.conn, record)
    }

    pub fn get(&self, path: &str) -> Result<Option<Record>> {
        let meta = self
            .conn
            .query_row(
                "SELECT flags, size, mtime FROM files WHERE path = ?1",
                params![path],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(db)?;
        let Some((flags, size, mtime)) = meta else {
            return Ok(None);
        };

        let mut statement = self
            .conn
            .prepare("SELECT message_id, file_id, nonce FROM chunks WHERE path = ?1 ORDER BY idx")
            .map_err(db)?;
        let rows = statement
            .query_map(params![path], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Vec<u8>>(2)?,
                ))
            })
            .map_err(db)?;
        let mut chunks = Vec::new();
        for row in rows {
            let (message_id, file_id, nonce) = row.map_err(db)?;
            let mut bytes = [0u8; NONCE];
            if nonce.len() == NONCE {
                bytes.copy_from_slice(&nonce);
            }
            chunks.push(Chunk {
                message_id: message_id as u32,
                file_id,
                nonce: bytes,
            });
        }

        Ok(Some(Record {
            path: path.to_string(),
            flags: flags as u16,
            size: size as u64,
            mtime: mtime as u64,
            chunks,
        }))
    }

    /// Records below `base` without their chunk lists, for folder listings.
    pub fn under(&self, base: &str) -> Result<Vec<Record>> {
        let pattern = if base.is_empty() {
            "%".to_string()
        } else {
            format!("{}/%", escape_like(base))
        };
        let mut statement = self
            .conn
            .prepare(
                "SELECT path, flags, size, mtime FROM files
                 WHERE path LIKE ?1 ESCAPE '\\' ORDER BY path",
            )
            .map_err(db)?;
        let rows = statement
            .query_map(params![pattern], |row| {
                Ok(Record {
                    path: row.get(0)?,
                    flags: row.get::<_, i64>(1)? as u16,
                    size: row.get::<_, i64>(2)? as u64,
                    mtime: row.get::<_, i64>(3)? as u64,
                    chunks: Vec::new(),
                })
            })
            .map_err(db)?;
        collect(rows)
    }

    /// One folder level below `base`, with `*.keep` markers shown as folders.
    pub fn children(&self, base: &str) -> Result<Vec<Record>> {
        let prefix = if base.is_empty() {
            String::new()
        } else {
            format!("{base}/")
        };
        let base_name = file_name(base);
        let mut folders: BTreeMap<String, Record> = BTreeMap::new();
        let mut files = Vec::new();

        for record in self.under(base)? {
            let Some(rest) = record.path.strip_prefix(&prefix) else {
                continue;
            };
            if rest.is_empty() {
                continue;
            }
            if let Some((head, _)) = rest.split_once('/') {
                let path = format!("{prefix}{head}");
                folders.entry(head.to_string()).or_insert(Record {
                    path,
                    flags: FLAG_KEEP,
                    size: 0,
                    mtime: record.mtime,
                    chunks: Vec::new(),
                });
                continue;
            }
            if record.flags & FLAG_KEEP != 0 {
                let stem = rest.strip_suffix(".keep").unwrap_or(rest);
                if stem == base_name {
                    continue;
                }
                let path = format!("{prefix}{stem}");
                folders.entry(stem.to_string()).or_insert(Record {
                    path,
                    flags: FLAG_KEEP,
                    size: 0,
                    mtime: record.mtime,
                    chunks: Vec::new(),
                });
                continue;
            }
            files.push(record);
        }

        let mut entries: Vec<Record> = folders.into_values().collect();
        entries.extend(files);
        Ok(entries)
    }

    pub fn search(&self, text: &str, limit: usize) -> Result<Vec<Record>> {
        let pattern = format!("%{}%", escape_like(text));
        let mut statement = self
            .conn
            .prepare(
                "SELECT path, flags, size, mtime FROM files
                 WHERE path LIKE ?1 ESCAPE '\\' AND (flags & 1) = 0
                 ORDER BY path LIMIT ?2",
            )
            .map_err(db)?;
        let rows = statement
            .query_map(params![pattern, limit as i64], |row| {
                Ok(Record {
                    path: row.get(0)?,
                    flags: row.get::<_, i64>(1)? as u16,
                    size: row.get::<_, i64>(2)? as u64,
                    mtime: row.get::<_, i64>(3)? as u64,
                    chunks: Vec::new(),
                })
            })
            .map_err(db)?;
        collect(rows)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO meta(key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(db)?;
        Ok(())
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |row| {
                row.get(0)
            })
            .optional()
            .map_err(db)
    }

    /// Writes the compact binary manifest to `path`, streamed from SQLite.
    pub fn write_manifest(&self, path: &Path) -> Result<()> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM files", [], |row| row.get(0))
            .map_err(db)?;
        let mut file = std::fs::File::create(path)?;
        file.write_all(&[FORMAT])?;
        write_u32(&mut file, count as u32)?;
        let mut statement = self
            .conn
            .prepare("SELECT path FROM files ORDER BY path")
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(db)?;
        for row in rows {
            let record = self
                .get(&row.map_err(db)?)?
                .ok_or_else(|| AppError::from("T-Drive index changed while saving it."))?;
            write_record(&mut file, &record)?;
        }
        Ok(())
    }

    /// Replaces the index with a manifest. The swap is one transaction, so a
    /// truncated download leaves the old index in place.
    pub fn read_manifest(&self, path: &Path) -> Result<usize> {
        let mut file = std::fs::File::open(path)?;
        let mut version = [0u8; 1];
        file.read_exact(&mut version)?;
        if version[0] != FORMAT {
            return Err(AppError::from("That T-Drive index uses an unknown format."));
        }
        let count = read_u32(&mut file)? as usize;

        let transaction = self.conn.unchecked_transaction().map_err(db)?;
        transaction
            .execute("DELETE FROM chunks", [])
            .map_err(db)?;
        transaction.execute("DELETE FROM files", []).map_err(db)?;
        for _ in 0..count {
            let record = read_record(&mut file)?;
            insert_into(&transaction, &record)?;
        }
        transaction.commit().map_err(db)?;
        Ok(count)
    }
}

fn insert_into(conn: &Connection, record: &Record) -> Result<()> {
    let message_id = record.chunks.first().map(|chunk| chunk.message_id).unwrap_or(0);
    conn.execute(
        "INSERT OR REPLACE INTO files(path, flags, size, mtime, message_id)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            record.path,
            record.flags as i64,
            record.size as i64,
            record.mtime as i64,
            message_id as i64
        ],
    )
    .map_err(db)?;
    conn.execute("DELETE FROM chunks WHERE path = ?1", params![record.path])
        .map_err(db)?;
    for (index, chunk) in record.chunks.iter().enumerate() {
        conn.execute(
            "INSERT INTO chunks(path, idx, message_id, file_id, nonce)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                record.path,
                index as i64,
                chunk.message_id as i64,
                chunk.file_id,
                &chunk.nonce[..]
            ],
        )
        .map_err(db)?;
    }
    Ok(())
}

fn collect<T, F>(rows: rusqlite::MappedRows<'_, F>) -> Result<Vec<T>>
where
    F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
{
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(db)?);
    }
    Ok(out)
}

fn escape_like(input: &str) -> String {
    input
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

// ---------------------------------------------------------------- records

fn write_u16(out: &mut impl Write, value: u16) -> Result<()> {
    out.write_all(&value.to_le_bytes())?;
    Ok(())
}

fn write_u32(out: &mut impl Write, value: u32) -> Result<()> {
    out.write_all(&value.to_le_bytes())?;
    Ok(())
}

fn write_u64(out: &mut impl Write, value: u64) -> Result<()> {
    out.write_all(&value.to_le_bytes())?;
    Ok(())
}

fn read_u16(input: &mut impl Read) -> Result<u16> {
    let mut bytes = [0u8; 2];
    input.read_exact(&mut bytes)?;
    Ok(u16::from_le_bytes(bytes))
}

fn read_u32(input: &mut impl Read) -> Result<u32> {
    let mut bytes = [0u8; 4];
    input.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn read_u64(input: &mut impl Read) -> Result<u64> {
    let mut bytes = [0u8; 8];
    input.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

/// Compact record: u16 flags, u16 path length, path, u64 size, u64 mtime,
/// u32 chunk count, then per chunk u32 message id, 24-byte nonce, u16 file id.
fn write_record(out: &mut impl Write, record: &Record) -> Result<()> {
    out.write_all(&[FORMAT])?;
    write_u16(out, record.flags)?;
    let path = record.path.as_bytes();
    if path.len() > u16::MAX as usize {
        return Err(AppError::from("That T-Drive path is too long."));
    }
    write_u16(out, path.len() as u16)?;
    out.write_all(path)?;
    write_u64(out, record.size)?;
    write_u64(out, record.mtime)?;
    write_u32(out, record.chunks.len() as u32)?;
    for chunk in &record.chunks {
        write_u32(out, chunk.message_id)?;
        out.write_all(&chunk.nonce)?;
        let file_id = chunk.file_id.as_bytes();
        if file_id.len() > u16::MAX as usize {
            return Err(AppError::from("That Telegram file id is too long."));
        }
        write_u16(out, file_id.len() as u16)?;
        out.write_all(file_id)?;
    }
    Ok(())
}

fn read_record(input: &mut impl Read) -> Result<Record> {
    let mut version = [0u8; 1];
    input.read_exact(&mut version)?;
    if version[0] != FORMAT {
        return Err(AppError::from("That T-Drive index uses an unknown format."));
    }
    let flags = read_u16(input)?;
    let path_len = read_u16(input)? as usize;
    let mut path = vec![0u8; path_len];
    input.read_exact(&mut path)?;
    let path = String::from_utf8(path)
        .map_err(|_| AppError::from("That T-Drive index is damaged."))?;
    let size = read_u64(input)?;
    let mtime = read_u64(input)?;
    let count = read_u32(input)? as usize;
    // A chunk is at least 31 bytes; refuse impossible counts before allocating.
    if count > 100_000_000 {
        return Err(AppError::from("That T-Drive index is damaged."));
    }
    let mut chunks = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let message_id = read_u32(input)?;
        let mut nonce = [0u8; NONCE];
        input.read_exact(&mut nonce)?;
        let file_len = read_u16(input)? as usize;
        let mut file_id = vec![0u8; file_len];
        input.read_exact(&mut file_id)?;
        let file_id = String::from_utf8(file_id)
            .map_err(|_| AppError::from("That T-Drive index is damaged."))?;
        chunks.push(Chunk {
            message_id,
            file_id,
            nonce,
        });
    }
    Ok(Record {
        path,
        flags,
        size,
        mtime,
        chunks,
    })
}

// ---------------------------------------------------------------- crypto

pub fn cipher(key: &str) -> Result<XChaCha20Poly1305> {
    let bytes = STANDARD
        .decode(key.trim())
        .map_err(|_| AppError::from("The T-Drive encryption key is damaged."))?;
    XChaCha20Poly1305::new_from_slice(&bytes)
        .map_err(|_| AppError::from("The T-Drive encryption key is damaged."))
}

fn encrypt(key: &XChaCha20Poly1305, path: &str, plain: &[u8]) -> Result<(Vec<u8>, [u8; NONCE])> {
    let mut nonce = [0u8; NONCE];
    rand::thread_rng().fill_bytes(&mut nonce);
    let sealed = key
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plain,
                aad: path.as_bytes(),
            },
        )
        .map_err(|_| AppError::from("Could not encrypt that file for T-Drive."))?;
    Ok((sealed, nonce))
}

fn decrypt(key: &XChaCha20Poly1305, path: &str, nonce: &[u8; NONCE], sealed: &[u8]) -> Result<Vec<u8>> {
    key.decrypt(
        XNonce::from_slice(nonce),
        Payload {
            msg: sealed,
            aad: path.as_bytes(),
        },
    )
    .map_err(|_| {
        AppError::from(
            "Could not decrypt that T-Drive file. The encryption key does not match this index.",
        )
    })
}

// ---------------------------------------------------------------- telegram

pub struct Client {
    agent: ureq::Agent,
    token: String,
    chat_id: String,
}

impl Client {
    pub fn new(config: Config) -> Result<Client> {
        if config.bot_token.trim().is_empty() || config.chat_id.trim().is_empty() {
            return Err(AppError::from("Reconnect this T-Drive account."));
        }
        // Building the cipher now catches a damaged key before any upload.
        cipher(&config.key)?;
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(30))
            .timeout_read(Duration::from_secs(300))
            .timeout_write(Duration::from_secs(300))
            .build();
        Ok(Client {
            agent,
            token: config.bot_token,
            chat_id: config.chat_id,
        })
    }

    fn url(&self, method: &str) -> String {
        format!("{API}/bot{}/{method}", self.token)
    }

    fn call(&self, method: &str, body: Value) -> Result<Value> {
        let response = self
            .agent
            .post(&self.url(method))
            .set("Content-Type", "application/json")
            .send_string(&body.to_string());
        read(response)
    }

    pub fn get_me(&self) -> Result<()> {
        self.call("getMe", Value::Null)?;
        Ok(())
    }

    pub fn get_chat(&self) -> Result<Value> {
        self.call("getChat", serde_json::json!({ "chat_id": self.chat_id }))
    }

    pub fn send_document(&self, name: &str, bytes: &[u8]) -> Result<(u32, String)> {
        self.send_document_reader(name, bytes.len() as u64, std::io::Cursor::new(bytes))
    }

    pub fn send_document_file(&self, name: &str, path: &Path) -> Result<(u32, String)> {
        let len = std::fs::metadata(path)?.len();
        self.send_document_reader(name, len, std::fs::File::open(path)?)
    }

    fn send_document_reader<R: Read>(
        &self,
        name: &str,
        len: u64,
        reader: R,
    ) -> Result<(u32, String)> {
        let boundary = format!("----LocalDrive{}", rand::random::<u64>());
        let head = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"chat_id\"\r\n\r\n{}\r\n\
             --{boundary}\r\nContent-Disposition: form-data; name=\"document\"; filename=\"{}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n",
            self.chat_id,
            name.replace('"', "_")
        );
        let tail = format!("\r\n--{boundary}--\r\n");
        let total = head.len() as u64 + len + tail.len() as u64;
        let body = std::io::Cursor::new(head.into_bytes())
            .chain(reader)
            .chain(std::io::Cursor::new(tail.into_bytes()));

        let response = self
            .agent
            .post(&self.url("sendDocument"))
            .set("User-Agent", USER_AGENT)
            .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
            .set("Content-Length", &total.to_string())
            .send(body);
        let result = read(response)?;
        let message_id = result
            .get("message_id")
            .and_then(Value::as_i64)
            .ok_or_else(|| AppError::from("Telegram accepted the upload but returned no message."))?;
        let file_id = result
            .get("document")
            .and_then(|document| document.get("file_id"))
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::from("Telegram accepted the upload but returned no file."))?;
        Ok((message_id as u32, file_id.to_string()))
    }

    pub fn get_file(&self, file_id: &str) -> Result<String> {
        let result = self.call("getFile", serde_json::json!({ "file_id": file_id }))?;
        result
            .get("file_path")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| AppError::from("Telegram could not locate that uploaded chunk."))
    }

    /// True when Telegram still holds the file, false when its message was deleted.
    pub fn file_available(&self, file_id: &str) -> Result<bool> {
        match self.get_file(file_id) {
            Ok(_) => Ok(true),
            Err(error) if is_missing(&error) => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub fn download_to(&self, file_path: &str, destination: &Path) -> Result<()> {
        let url = format!("{API}/file/bot{}/{}", self.token, file_path);
        let response = self
            .agent
            .get(&url)
            .set("User-Agent", USER_AGENT)
            .call()
            .map_err(transport)?;
        let mut reader = response.into_reader();
        let mut file = std::fs::File::create(destination)?;
        std::io::copy(&mut reader, &mut file)?;
        Ok(())
    }

    pub fn download_bytes(&self, file_path: &str) -> Result<Vec<u8>> {
        let url = format!("{API}/file/bot{}/{}", self.token, file_path);
        let response = self
            .agent
            .get(&url)
            .set("User-Agent", USER_AGENT)
            .call()
            .map_err(transport)?;
        let mut bytes = Vec::new();
        response.into_reader().read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    pub fn delete_message(&self, message_id: u32) {
        let _ = self.call(
            "deleteMessage",
            serde_json::json!({ "chat_id": self.chat_id, "message_id": message_id }),
        );
    }

    pub fn pin_message(&self, message_id: u32) {
        let _ = self.call(
            "pinChatMessage",
            serde_json::json!({
                "chat_id": self.chat_id,
                "message_id": message_id,
                "disable_notification": true
            }),
        );
    }

    pub fn pinned_file_id(&self) -> Result<String> {
        let chat = self.get_chat()?;
        chat.get("pinned_message")
            .and_then(|message| message.get("document"))
            .and_then(|document| document.get("file_id"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| {
                AppError::from(
                    "This chat has no pinned T-Drive index. Pin the manifest in a channel the bot manages.",
                )
            })
    }
}

fn read(outcome: std::result::Result<ureq::Response, ureq::Error>) -> Result<Value> {
    let response = match outcome {
        Ok(response) => response,
        Err(ureq::Error::Status(_, response)) => response,
        Err(ureq::Error::Transport(error)) => {
            return Err(transport(ureq::Error::Transport(error)))
        }
    };
    let text = response
        .into_string()
        .map_err(|_| AppError::from("Telegram returned an unreadable response."))?;
    let value: Value = serde_json::from_str(text.trim())
        .map_err(|_| AppError::from("Telegram returned an unreadable response."))?;
    if value.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(telegram_failure(&value));
    }
    Ok(value.get("result").cloned().unwrap_or(Value::Null))
}

fn transport(error: ureq::Error) -> AppError {
    let message = error.to_string().to_ascii_lowercase();
    if message.contains("timed out") || message.contains("timeout") {
        AppError::from("Telegram timed out. Try again.")
    } else {
        AppError::from("Could not reach Telegram. Check your connection and try again.")
    }
}

fn telegram_failure(root: &Value) -> AppError {
    let description = root
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let message = if description.contains("message not found")
        || description.contains("wrong file identifier")
        || description.contains("invalid file_id")
        || description.contains("file is not available")
        || description.contains("message to delete not found")
    {
        "That Telegram file is no longer available."
    } else if description.contains("chat not found") {
        "Telegram could not find that chat. Start a chat with the bot first."
    } else if description.contains("unauthorized") {
        "Telegram rejected the bot token."
    } else if description.contains("not found") {
        "Telegram rejected the bot token."
    } else if description.contains("not enough rights") || description.contains("forbidden") {
        "The bot may not post in that chat. Add it as an administrator of the channel."
    } else if description.contains("too many requests") {
        "Telegram is limiting requests. Try again in a minute."
    } else {
        "Telegram did not complete the request."
    };
    AppError::from(message)
}

fn is_missing(error: &AppError) -> bool {
    error.0.contains("no longer available")
}

// ---------------------------------------------------------------- transfer

pub fn join(base: &str, name: &str) -> String {
    normalize_path(&format!("{base}/{name}"))
}

/// Deletes a file's Telegram chunks and its index row.
pub fn delete_file(index: &Index, client: &Client, path: &str) -> Result<()> {
    let record = index
        .get(path)?
        .ok_or_else(|| AppError::from("That file no longer exists in T-Drive."))?;
    if record.flags & FLAG_KEEP != 0 {
        return Err(AppError::from("That is a folder, not a file."));
    }
    for chunk in &record.chunks {
        client.delete_message(chunk.message_id);
    }
    index.remove(path)
}

/// Deletes every file and empty-folder marker below `path`.
pub fn delete_folder(index: &Index, client: &Client, path: &str) -> Result<usize> {
    let records = index.under(path)?;
    let mut removed = 0;
    for record in records {
        for chunk in &record.chunks {
            client.delete_message(chunk.message_id);
        }
        index.remove(&record.path)?;
        removed += 1;
    }
    Ok(removed)
}

/// Removes index rows whose Telegram chunks were deleted by hand. Returns
/// `(checked, removed)`. It samples the first and last chunk of each file, so a
/// folder with many files stays quick.
pub fn prune_missing(index: &Index, client: &Client) -> Result<(usize, usize)> {
    let paths = index.paths()?;
    let mut checked = 0;
    let mut removed = 0;
    for path in paths {
        let Some(record) = index.get(&path)? else {
            continue;
        };
        if record.flags & FLAG_KEEP != 0 || record.chunks.is_empty() {
            continue;
        }
        checked += 1;
        let last = record.chunks.len() - 1;
        let dead = !client.file_available(&record.chunks[0].file_id)?
            || (last != 0 && !client.file_available(&record.chunks[last].file_id)?);
        if dead {
            index.remove(&path)?;
            removed += 1;
        }
    }
    Ok((checked, removed))
}

/// Encrypts and uploads one local file, then records it in the index.
pub fn upload(index: &Index, client: &Client, key: &XChaCha20Poly1305, folder: &str, source: &Path) -> Result<Record> {
    let name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| AppError::from("That file name is not valid."))?;
    let path = join(folder, name);
    if path.is_empty() {
        return Err(AppError::from("That file name is not valid."));
    }
    let meta = std::fs::metadata(source)?;
    if !meta.is_file() {
        return Err(AppError::from("Only files can be uploaded to T-Drive."));
    }
    let mut source_file = std::fs::File::open(source)?;
    upload_stream(
        index,
        client,
        key,
        &path,
        &mut source_file,
        meta.len(),
        meta.modified().map(epoch).unwrap_or(0),
        false,
    )
}

/// Shared upload core for the dashboard and the WebDAV mount.
pub fn upload_stream(
    index: &Index,
    client: &Client,
    key: &XChaCha20Poly1305,
    path: &str,
    reader: &mut dyn Read,
    size: u64,
    mtime: u64,
    replace: bool,
) -> Result<Record> {
    let old = index.get(path)?;
    if old.is_some() && !replace {
        return Err(AppError::from("A file with that name already exists in this folder."));
    }

    let mut chunks = Vec::new();
    let mut sent: Vec<u32> = Vec::new();
    let mut index_no = 0u32;
    let mut buffer = vec![0u8; CHUNK];

    let result = (|| -> Result<()> {
        loop {
            let mut filled = 0;
            while filled < CHUNK {
                match reader.read(&mut buffer[filled..])? {
                    0 => break,
                    read => filled += read,
                }
            }
            if filled == 0 {
                break;
            }
            let (sealed, nonce) = encrypt(key, path, &buffer[..filled])?;
            let document = format!("{}-{index_no}.bin", file_name(path));
            let (message_id, file_id) = client.send_document(&document, &sealed)?;
            sent.push(message_id);
            chunks.push(Chunk {
                message_id,
                file_id,
                nonce,
            });
            index_no += 1;
        }
        Ok(())
    })();

    if let Err(error) = result {
        for message_id in sent {
            client.delete_message(message_id);
        }
        return Err(error);
    }

    if let Some(old) = old {
        for chunk in &old.chunks {
            client.delete_message(chunk.message_id);
        }
    }

    let record = Record {
        path: path.to_string(),
        flags: FLAG_ENCRYPTED,
        size,
        mtime,
        chunks,
    };
    index.insert(&record)?;
    Ok(record)
}

/// Downloads and decrypts a record into `destination`. A partial file is
/// removed, so a failed transfer never leaves a half-written result.
pub fn download(
    index: &Index,
    client: &Client,
    key: &XChaCha20Poly1305,
    path: &str,
    destination: &Path,
) -> Result<()> {
    let record = index
        .get(path)?
        .ok_or_else(|| AppError::from("That file no longer exists in T-Drive."))?;
    if record.flags & FLAG_KEEP != 0 {
        return Err(AppError::from("That is an empty-folder marker, not a file."));
    }

    let temporary = destination.with_extension("tdrive-part");
    let result = (|| -> Result<()> {
        let mut file = std::fs::File::create(&temporary)?;
        for chunk in &record.chunks {
            let remote = match client.get_file(&chunk.file_id) {
                Ok(remote) => remote,
                Err(error) if is_missing(&error) => {
                    index.remove(&record.path)?;
                    let _ = sync_manifest(index, client);
                    return Err(AppError::from(
                        "That file was removed in Telegram, so it was removed from the T-Drive index.",
                    ));
                }
                Err(error) => return Err(error),
            };
            let sealed = client.download_bytes(&remote)?;
            let plain = decrypt(key, &record.path, &chunk.nonce, &sealed)?;
            file.write_all(&plain)?;
        }
        file.sync_all()?;
        Ok(())
    })();

    if let Err(error) = result {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    let _ = std::fs::remove_file(destination);
    std::fs::rename(&temporary, destination)?;
    Ok(())
}

pub fn sync_manifest(index: &Index, client: &Client) -> Result<()> {
    let work = index.temp_manifest();
    index.write_manifest(&work)?;
    let previous = index
        .meta("manifest_message_id")?
        .and_then(|value| value.parse::<u32>().ok());
    let result = client.send_document_file("tdrive-index.bin", &work);
    let _ = std::fs::remove_file(&work);
    let (message_id, file_id) = result?;
    index.set_meta("manifest_message_id", &message_id.to_string())?;
    index.set_meta("manifest_file_id", &file_id)?;
    client.pin_message(message_id);
    if let Some(old) = previous {
        if old != message_id {
            client.delete_message(old);
        }
    }
    Ok(())
}

pub fn rebuild(index: &Index, client: &Client) -> Result<usize> {
    let work = index.temp_manifest();
    let result = (|| -> Result<usize> {
        let file_id = client.pinned_file_id()?;
        let remote = client.get_file(&file_id)?;
        client.download_to(&remote, &work)?;
        index.read_manifest(&work)
    })();
    let _ = std::fs::remove_file(&work);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "localdrive-test-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("sqlite-wal"));
        let _ = std::fs::remove_file(path.with_extension("sqlite-shm"));
        path
    }

    fn sample() -> Record {
        Record {
            path: "aloo/potol/data.bin".into(),
            flags: FLAG_ENCRYPTED,
            size: 500,
            mtime: 1_700_000_000,
            chunks: vec![
                Chunk {
                    message_id: 42,
                    file_id: "first".into(),
                    nonce: [7u8; NONCE],
                },
                Chunk {
                    message_id: 43,
                    file_id: "second".into(),
                    nonce: [9u8; NONCE],
                },
            ],
        }
    }

    #[test]
    fn paths_are_lower_case_and_slash_only() {
        assert_eq!(normalize_path("/Aloo\\Potol/"), "aloo/potol");
        assert_eq!(join("Aloo", "Data.TXT"), "aloo/data.txt");
        assert_eq!(file_name("aloo/potol/data.bin"), "data.bin");
    }

    #[test]
    fn records_round_trip_compactly() {
        let mut bytes = Vec::new();
        write_record(&mut bytes, &sample()).unwrap();
        let record = read_record(&mut bytes.as_slice()).unwrap();
        assert_eq!(record.path, "aloo/potol/data.bin");
        assert_eq!(record.flags, FLAG_ENCRYPTED);
        assert_eq!(record.size, 500);
        assert_eq!(record.chunks.len(), 2);
        assert_eq!(record.chunks[1].message_id, 43);
        assert_eq!(record.chunks[1].file_id, "second");
        assert_eq!(record.chunks[1].nonce, [9u8; NONCE]);
    }

    #[test]
    fn chunks_decrypt_with_their_path() {
        let key = cipher(&new_key()).unwrap();
        let (sealed, nonce) = encrypt(&key, "aloo/a.bin", b"hello").unwrap();
        assert_eq!(decrypt(&key, "aloo/a.bin", &nonce, &sealed).unwrap(), b"hello");
        assert!(decrypt(&key, "aloo/b.bin", &nonce, &sealed).is_err());
    }

    #[test]
    fn index_keeps_keep_markers_out_of_search() {
        let path = temp("index.sqlite");
        let index = Index::open(&path).unwrap();
        index.insert(&sample()).unwrap();
        index
            .insert(&Record {
                path: "aloo/aloo.keep".into(),
                flags: FLAG_KEEP,
                size: 0,
                mtime: 0,
                chunks: Vec::new(),
            })
            .unwrap();
        assert_eq!(index.under("aloo").unwrap().len(), 2);
        assert_eq!(index.search("keep", 10).unwrap().len(), 0);
        assert_eq!(index.search("data", 10).unwrap()[0].path, "aloo/potol/data.bin");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn folder_children_show_markers_as_folders() {
        let path = temp("children.sqlite");
        let index = Index::open(&path).unwrap();
        index.insert(&sample()).unwrap();
        index
            .insert(&Record {
                path: "empty/empty.keep".into(),
                flags: FLAG_KEEP,
                size: 0,
                mtime: 0,
                chunks: Vec::new(),
            })
            .unwrap();

        let root = index.children("").unwrap();
        assert!(root.iter().any(|record| record.path == "aloo" && record.flags & FLAG_KEEP != 0));
        assert!(root.iter().any(|record| record.path == "empty" && record.flags & FLAG_KEEP != 0));
        assert!(!root.iter().any(|record| record.path.ends_with(".keep")));

        let inside = index.children("empty").unwrap();
        assert!(inside.is_empty());
        assert_eq!(index.children("aloo").unwrap()[0].path, "aloo/potol");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn manifest_rebuilds_a_lost_index() {
        let source = temp("source.sqlite");
        let target = temp("target.sqlite");
        let manifest = temp("manifest.bin");
        {
            let index = Index::open(&source).unwrap();
            index.insert(&sample()).unwrap();
            index.write_manifest(&manifest).unwrap();
        }
        {
            let index = Index::open(&target).unwrap();
            assert_eq!(index.read_manifest(&manifest).unwrap(), 1);
            let record = index.get("aloo/potol/data.bin").unwrap().unwrap();
            assert_eq!(record.chunks.len(), 2);
            assert_eq!(record.chunks[0].file_id, "first");
        }
        let _ = std::fs::remove_file(&source);
        let _ = std::fs::remove_file(&target);
        let _ = std::fs::remove_file(&manifest);
    }
}
