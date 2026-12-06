use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::error::{AppError, Result};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct RunOutput {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

pub fn base_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn runnable(path: &Path) -> bool {
    Command::new(path)
        .arg("version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Find the bundled rclone engine, falling back to a copy next to the app or on PATH.
pub fn locate() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Ok(path) = std::env::var("LOCALDRIVE_RCLONE") {
        candidates.push(PathBuf::from(path));
    }
    let exe = std::env::current_exe().ok();
    if let Some(dir) = exe.as_deref().and_then(Path::parent) {
        candidates.push(dir.join("rclone.exe"));
        candidates.push(dir.join("rclone-x86_64-pc-windows-msvc.exe"));
        candidates.push(dir.join("rclone-x86_64-pc-windows-gnu.exe"));
    }
    candidates.push(PathBuf::from("binaries/rclone-x86_64-pc-windows-msvc.exe"));
    candidates.push(PathBuf::from("binaries/rclone-x86_64-pc-windows-gnu.exe"));
    candidates.push(PathBuf::from("src-tauri/binaries/rclone-x86_64-pc-windows-msvc.exe"));
    candidates.push(PathBuf::from("src-tauri/binaries/rclone-x86_64-pc-windows-gnu.exe"));

    if let Some(found) = candidates.into_iter().find(|path| path.is_file() && runnable(path)) {
        return Some(found);
    }

    let on_path = PathBuf::from("rclone.exe");
    runnable(&on_path).then_some(on_path)
}

pub fn version_of(engine: &Path) -> Option<String> {
    let output = Command::new(engine).arg("version").stdin(Stdio::null()).output().ok()?;
    let first = String::from_utf8_lossy(&output.stdout).lines().next()?.trim().to_string();
    first.starts_with("rclone v").then_some(first)
}

pub fn ensure_config(dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join("rclone.conf");
    if !path.exists() {
        std::fs::write(&path, "")?;
    }
    Ok(path)
}

pub fn run(engine: &Path, config: &Path, args: &[String], timeout: Duration) -> Result<RunOutput> {
    let mut command = base_command(engine);
    command.arg("--config").arg(config).args(args);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = command
        .spawn()
        .map_err(|_| AppError::from("Could not start the rclone engine."))?;

    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let out_thread = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        text
    });
    let err_thread = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AppError::from("The rclone engine timed out."));
            }
            None => std::thread::sleep(Duration::from_millis(40)),
        }
    };

    Ok(RunOutput {
        ok: status.success(),
        stdout: out_thread.join().unwrap_or_default(),
        stderr: err_thread.join().unwrap_or_default(),
    })
}

pub fn remote_types(engine: &Path, config: &Path) -> Result<BTreeMap<String, String>> {
    let output = run(
        engine,
        config,
        &["config".into(), "dump".into()],
        Duration::from_secs(20),
    )?;
    if !output.ok {
        return Err(AppError::from("Could not read the local rclone config."));
    }
    let parsed: serde_json::Value = serde_json::from_str(output.stdout.trim())?;
    let mut remotes = BTreeMap::new();
    if let Some(map) = parsed.as_object() {
        for (name, value) in map {
            if let Some(kind) = value.get("type").and_then(|v| v.as_str()) {
                remotes.insert(name.clone(), kind.to_string());
            }
        }
    }
    Ok(remotes)
}

pub fn next_name(engine: &Path, config: &Path, prefix: &str) -> Result<String> {
    let remotes = remote_types(engine, config).unwrap_or_default();
    for index in 1..10_000 {
        let name = format!("{prefix}{index}");
        if !remotes.contains_key(&name) {
            return Ok(name);
        }
    }
    Err(AppError::from("No free account slot is available."))
}

pub fn create_remote(
    engine: &Path,
    config: &Path,
    name: &str,
    kind: &str,
    pairs: &[(&str, &str)],
) -> Result<()> {
    let mut args = vec!["config".into(), "create".into(), name.into(), kind.into()];
    for (key, value) in pairs {
        args.push((*key).to_string());
        args.push((*value).to_string());
    }
    let output = run(engine, config, &args, Duration::from_secs(45))?;
    if !output.ok {
        return Err(AppError::from("rclone could not save the account."));
    }
    Ok(())
}

pub fn delete_remote(engine: &Path, config: &Path, name: &str) -> Result<()> {
    let output = run(
        engine,
        config,
        &["config".into(), "delete".into(), name.into()],
        Duration::from_secs(20),
    )?;
    if !output.ok {
        return Err(AppError::from("rclone could not remove the account."));
    }
    Ok(())
}

/// rclone stores provider passwords in this reversible obscuring, not in plain text.
pub fn obscure_password(engine: &Path, config: &Path, password: &str) -> Result<String> {
    let output = run(
        engine,
        config,
        &["obscure".into(), password.to_string()],
        Duration::from_secs(20),
    )?;
    let value = output.stdout.trim().to_string();
    if !output.ok || value.is_empty() {
        return Err(AppError::from("Could not secure the password for rclone."));
    }
    Ok(value)
}

/// Reduce provider failures to a fixed vocabulary: rclone errors can include cookies,
/// URLs and account details, and none of that should reach the UI or a log file.
pub fn friendly_provider_error(stderr: &str, provider: &str) -> String {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("401") || lower.contains("cookie") || lower.contains("unauthor") {
        return format!("{provider} rejected the saved session. Sign in again and paste a fresh cookie.");
    }
    if lower.contains("403") || lower.contains("forbidden") {
        return format!("{provider} refused access to this account.");
    }
    if lower.contains("429") || lower.contains("too many requests") {
        return format!("{provider} is throttling requests. Try again in a few minutes.");
    }
    if lower.contains("timeout") || lower.contains("timed out") || lower.contains("connection") {
        return format!("Could not reach {provider}. Check your connection and try again.");
    }
    format!("{provider} did not accept this account. Check the details and try again.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_errors_are_not_echoed() {
        let message = friendly_provider_error("HTTP 401 cookie=SECRET", "TeraBox");
        assert!(!message.contains("SECRET"));
        assert!(message.contains("rejected"));
    }
}
