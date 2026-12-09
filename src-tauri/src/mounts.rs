use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;

use crate::error::{AppError, Result};
use crate::store::MountRecord;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;

const CACHE_LIMIT: &str = "10G";

pub fn drive_path(letter: &str) -> PathBuf {
    PathBuf::from(format!("{letter}:\\"))
}

pub fn normalize_drive(input: &str) -> Result<String> {
    let cleaned = input.trim().trim_end_matches(':').to_ascii_uppercase();
    let mut chars = cleaned.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), None) if letter.is_ascii_uppercase() && !matches!(letter, 'A' | 'B' | 'C') => {
            Ok(letter.to_string())
        }
        _ => Err(AppError::from("Choose a drive letter between D and Z.")),
    }
}

pub fn free_letters(excluded: &[String]) -> Vec<String> {
    ('D'..='Z')
        .filter(|letter| {
            let name = letter.to_string();
            !excluded.contains(&name) && !drive_path(&name).exists()
        })
        .map(|letter| letter.to_string())
        .collect()
}

pub fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .ok()
        .and_then(|listener| listener.local_addr().ok())
        .map(|address| address.port())
        .unwrap_or(55700)
}

pub fn random_secret() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("{nanos:016x}{:08x}", std::process::id())
}

/// rclone parses a connection-string `pass` the same way as a config file, so
/// the bridge secret has to be obscured with rclone's own algorithm first.
pub fn obscure(engine: &Path, secret: &str) -> Result<String> {
    let output = crate::engine::base_command(engine)
        .arg("obscure")
        .arg(secret)
        .output()
        .map_err(|_| AppError::from("Could not prepare the mount password."))?;
    if !output.status.success() {
        return Err(AppError::from("Could not prepare the mount password."));
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if value.is_empty() {
        return Err(AppError::from("Could not prepare the mount password."));
    }
    Ok(value)
}

fn rc(record: &MountRecord, path: &str, body: &str, timeout: Duration) -> Option<String> {
    let address = format!("127.0.0.1:{}", record.port);
    let socket = address.parse().ok()?;
    let mut stream = TcpStream::connect_timeout(&socket, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;

    let auth = STANDARD.encode(format!("{}:{}", record.user, record.pass));
    let request = format!(
        "POST /{path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Basic {auth}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).ok()?;

    let mut buffer = Vec::new();
    stream.read_to_end(&mut buffer).ok()?;
    let text = String::from_utf8_lossy(&buffer);
    if !(text.starts_with("HTTP/1.1 200") || text.starts_with("HTTP/1.0 200")) {
        return None;
    }
    Some(text.split("\r\n\r\n").nth(1).unwrap_or("").to_string())
}

pub fn is_alive(record: &MountRecord) -> bool {
    rc(record, "core/pid", "{}", Duration::from_millis(900))
        .map(|body| body.contains("\"pid\""))
        .unwrap_or(false)
}

fn log_tail(path: &Path) -> String {
    let Ok(mut file) = std::fs::File::open(path) else {
        return String::new();
    };
    let length = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let start = length.saturating_sub(32768);
    let _ = file.seek(SeekFrom::Start(start));
    let mut text = String::new();
    let _ = file.read_to_string(&mut text);
    text
}

pub fn log_path(config: &Path, id: &str) -> PathBuf {
    config
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("cache")
        .join(id)
        .join("mount.log")
}

pub fn read_log(config: &Path, id: &str) -> String {
    log_tail(&log_path(config, id))
}

fn mount_error(log: &str) -> String {
    let lower = log.to_ascii_lowercase();
    if lower.contains("winfsp") || lower.contains("fuse") {
        return "WinFsp is not installed. Install WinFsp 2.x, then mount again.".into();
    }
    if lower.contains("401") || lower.contains("cookie") || lower.contains("unauthor") {
        return "The provider rejected the saved session. Connect the account again.".into();
    }
    if lower.contains("403") || lower.contains("forbidden") {
        return "The provider refused access to this account.".into();
    }
    if lower.contains("429") || lower.contains("too many requests") {
        return "The provider is throttling requests. Try again in a few minutes.".into();
    }
    if lower.contains("already in use") || lower.contains("mountpoint") {
        return "That drive letter is already in use. Pick another.".into();
    }
    if lower.contains("error") {
        return "The drive could not be mounted. Check the account and try again.".into();
    }
    "The drive did not start in time. Install WinFsp and try again.".into()
}

fn kill(pid: u32) {
    if pid == 0 {
        return;
    }
    let mut command = Command::new("taskkill");
    command
        .arg("/PID")
        .arg(pid.to_string())
        .arg("/T")
        .arg("/F")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = command.status();
}

pub fn start(
    engine: &Path,
    config: &Path,
    record: &mut MountRecord,
    label: &str,
    remote: &str,
) -> Result<()> {
    std::fs::create_dir_all(&record.cache_dir)?;
    let log_path = Path::new(&record.cache_dir).join("mount.log");

    let mut command = Command::new(engine);
    command
        .arg("mount")
        .arg(remote)
        .arg(format!("{}:", record.drive))
        .arg("--config")
        .arg(config)
        .arg("--volname")
        .arg(label.chars().take(32).collect::<String>())
        .arg("--vfs-cache-mode")
        .arg("full")
        .arg("--vfs-cache-max-size")
        .arg(CACHE_LIMIT)
        .arg("--cache-dir")
        .arg(&record.cache_dir)
        .arg("--dir-cache-time")
        .arg("30s")
        .arg("--rc")
        .arg("--rc-addr")
        .arg(format!("127.0.0.1:{}", record.port))
        .arg("--rc-user")
        .arg(&record.user)
        .arg("--rc-pass")
        .arg(&record.pass)
        .arg("--log-file")
        .arg(&log_path)
        .arg("--log-level")
        .arg("INFO")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW);
    }

    let child = command
        .spawn()
        .map_err(|_| AppError::from("Could not start the mount engine."))?;
    record.pid = child.id();
    drop(child);

    let path = drive_path(&record.drive);
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if path.exists() {
            return Ok(());
        }
        if !is_alive(record) {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }

    let tail = log_tail(&log_path);
    kill(record.pid);
    Err(AppError(mount_error(&tail)))
}

pub fn unmount(record: &MountRecord) -> Result<()> {
    let _ = rc(record, "core/quit", "{}", Duration::from_secs(2));

    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if !is_alive(record) {
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    if is_alive(record) {
        kill(record.pid);
    }

    let path = drive_path(&record.drive);
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && path.exists() {
        std::thread::sleep(Duration::from_millis(120));
    }
    Ok(())
}

pub fn cleanup(record: &MountRecord) -> bool {
    is_alive(record) || drive_path(&record.drive).exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_letters_are_validated() {
        assert_eq!(normalize_drive("x").unwrap(), "X");
        assert_eq!(normalize_drive(" Z: ").unwrap(), "Z");
        assert!(normalize_drive("C").is_err());
        assert!(normalize_drive("AB").is_err());
        assert!(normalize_drive("").is_err());
    }

    #[test]
    fn used_and_system_letters_are_skipped() {
        let letters = free_letters(&["Z".to_string()]);
        assert!(!letters.contains(&"Z".to_string()));
        for reserved in ["A", "B", "C"] {
            assert!(!letters.contains(&reserved.to_string()));
        }
    }
}
