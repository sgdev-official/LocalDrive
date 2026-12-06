use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::error::{AppError, Result};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Serialize)]
struct Progress {
    stage: &'static str,
    url: Option<String>,
    message: Option<String>,
}

fn emit(app: &AppHandle, stage: &'static str, url: Option<String>, message: Option<String>) {
    let _ = app.emit(
        "oauth-progress",
        Progress {
            stage,
            url,
            message,
        },
    );
}

pub fn open_url(url: &str) -> Result<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(AppError::from("Only web links can be opened."));
    }
    let mut command = Command::new("rundll32.exe");
    command
        .arg("url.dll,FileProtocolHandler")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.spawn()?;
    Ok(())
}

fn extract_url(line: &str) -> Option<String> {
    let start = line.find("http://127.0.0.1:")?;
    // The redirect notice line also contains a URL; only the /auth?state= link is openable.
    let candidate = line[start..]
        .split_whitespace()
        .next()?
        .trim_end_matches(|c: char| matches!(c, '"' | '\'' | ')' | ',' | '.'));
    candidate.contains("/auth?state=").then(|| candidate.to_string())
}

fn extract_token(stdout: &str) -> Option<String> {
    let marker = "Paste the following into your remote machine --->";
    let after = stdout.split_once(marker)?.1;
    let body = after.split("<---End paste").next()?.trim();
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    value.get("access_token")?;
    Some(value.to_string())
}

/// Runs `rclone authorize drive` and returns a single-line token JSON.
pub fn authorize(
    engine_path: &Path,
    config: &Path,
    app: &AppHandle,
    cancel: Arc<AtomicBool>,
) -> Result<String> {
    emit(app, "launching", None, None);

    let mut command = Command::new(engine_path);
    command
        .arg("authorize")
        .arg("drive")
        .arg("--auth-no-open-browser")
        .arg("--config")
        .arg(config)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = command
        .spawn()
        .map_err(|_| AppError::from("Could not start Google sign-in."))?;

    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");

    let out_thread = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = BufReader::new(stdout).read_to_string(&mut text);
        text
    });

    let (tx, rx) = channel::<String>();
    let err_thread = std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(|line| line.ok()) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    let deadline = Instant::now() + Duration::from_secs(300);
    let mut opened = false;
    let mut finished = false;

    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(AppError::from("Sign-in cancelled."));
        }

        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(line) => {
                if !opened {
                    if let Some(url) = extract_url(&line) {
                        opened = true;
                        let _ = open_url(&url);
                        emit(app, "waiting", Some(url), None);
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                finished = true;
            }
        }

        if finished {
            break;
        }

        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(AppError::from(
                "Google sign-in timed out. Close the browser tab and try again.",
            ));
        }
    }

    let status = child.wait()?;
    let stdout_text = out_thread.join().unwrap_or_default();
    let _ = err_thread.join();

    if !status.success() {
        return Err(AppError::from(
            "Google sign-in was closed or declined. Try again.",
        ));
    }

    let token = extract_token(&stdout_text)
        .ok_or_else(|| AppError::from("Google did not return an access token."))?;
    emit(app, "finishing", None, None);
    Ok(token)
}

pub fn report_error(app: &AppHandle, message: &str) {
    emit(app, "error", None, Some(message.to_string()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_extracted_from_authorize_output() {
        let output = "noise\nPaste the following into your remote machine --->\n{\n  \"access_token\": \"abc\",\n  \"refresh_token\": \"def\"\n}\n<---End paste\nafter";
        let token = extract_token(output).expect("token");
        assert!(token.contains("\"access_token\":\"abc\""));
        assert!(!token.contains('\n'));
    }

    #[test]
    fn urls_are_found_in_log_lines() {
        let line = "2026/01/01 NOTICE: Please go to the following link: http://127.0.0.1:53682/auth?state=x";
        assert_eq!(
            extract_url(line).unwrap(),
            "http://127.0.0.1:53682/auth?state=x"
        );
        assert!(extract_url("no link here").is_none());
    }

    #[test]
    fn the_redirect_notice_is_not_opened() {
        let line = "2026/01/01 NOTICE: Make sure your Redirect URL is set to \"http://127.0.0.1:53682/\" in your custom config.";
        assert!(extract_url(line).is_none());
    }
}
