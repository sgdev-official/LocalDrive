use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::engine;
use crate::error::{AppError, Result};
use crate::mounts;
use crate::oauth;
use crate::store::{Account, MountRecord};

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    id: String,
    provider: String,
    label: String,
    mounted: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MountView {
    id: String,
    remote: String,
    drive: String,
    started: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    engine: Option<String>,
    accounts: Vec<AccountView>,
    mounts: Vec<MountView>,
    letters: Vec<String>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn clean_label(label: &str, fallback: String) -> String {
    let trimmed: String = label.trim().chars().take(60).collect();
    if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    }
}

fn fallback_label(provider: &str, remote: &str) -> String {
    let (prefix, name) = if provider == "drive" {
        ("gdrive", "Google Drive")
    } else {
        ("terabox", "TeraBox")
    };
    let index = remote.strip_prefix(prefix).unwrap_or("1");
    format!("{name} {index}")
}

pub fn status_inner(app: &AppHandle) -> Result<Status> {
    let state = app.state::<crate::AppState>();

    // Runs a subprocess, so it must not hold the store lock.
    let remotes: Option<BTreeMap<String, String>> = state
        .engine
        .as_ref()
        .and_then(|engine| engine::remote_types(engine, &state.config).ok());

    let mut store = lock(&state.store);

    let before = store.mounts.len() + store.accounts.len();
    store.mounts.retain(|record| mounts::cleanup(record));

    if let Some(remotes) = remotes {
        store
            .accounts
            .retain(|account| remotes.get(&account.id) == Some(&account.provider));
    }

    if store.mounts.len() + store.accounts.len() != before {
        let _ = store.save(&state.store_path);
    }

    let excluded: Vec<String> = store.mounts.iter().map(|record| record.drive.clone()).collect();
    let accounts = store
        .accounts
        .iter()
        .map(|account| AccountView {
            id: account.id.clone(),
            provider: account.provider.clone(),
            label: account.label.clone(),
            mounted: store
                .mounts
                .iter()
                .find(|record| record.remote == account.id)
                .map(|record| record.drive.clone()),
        })
        .collect();

    Ok(Status {
        engine: state.version.clone(),
        accounts,
        mounts: store
            .mounts
            .iter()
            .map(|record| MountView {
                id: record.remote.clone(),
                remote: record.remote.clone(),
                drive: record.drive.clone(),
                started: record.started,
            })
            .collect(),
        letters: mounts::free_letters(&excluded),
    })
}

fn require_engine(state: &crate::AppState) -> Result<PathBuf> {
    state.engine.clone().ok_or_else(|| {
        AppError::from("The rclone engine is missing. Run `npm run fetch:engine` and reopen LocalDrive.")
    })
}

async fn offload<T, F>(work: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| AppError(format!("Background task failed: {error}")))?
}

#[tauri::command]
pub async fn get_status(app: AppHandle) -> Result<Status> {
    offload(move || status_inner(&app)).await
}

#[tauri::command]
pub async fn add_google(app: AppHandle, label: String) -> Result<Status> {
    let worker = app.clone();
    offload(move || add_google_inner(&worker, label)).await
}

fn add_google_inner(app: &AppHandle, label: String) -> Result<Status> {
    let state = app.state::<crate::AppState>();
    let engine_path = require_engine(&state)?;
    let config = state.config.clone();
    let name = engine::next_name(&engine_path, &config, "gdrive")?;

    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let mut slot = lock(&state.oauth);
        if slot.is_some() {
            return Err(AppError::from("A sign-in is already in progress."));
        }
        *slot = Some(cancel.clone());
    }

    let result = (|| -> Result<()> {
        let token = oauth::authorize(&engine_path, &config, app, cancel.clone())?;
        engine::create_remote(&engine_path, &config, &name, "drive", &[("token", token.as_str())])?;
        Ok(())
    })();

    *lock(&state.oauth) = None;

    if let Err(error) = result {
        let _ = engine::delete_remote(&engine_path, &config, &name);
        oauth::report_error(app, &error.0);
        return Err(error);
    }

    let label = clean_label(&label, fallback_label("drive", &name));
    {
        let mut store = lock(&state.store);
        store.accounts.push(Account {
            id: name,
            provider: "drive".into(),
            label,
            created: now(),
        });
        store.save(&state.store_path)?;
    }
    status_inner(app)
}

const LOGIN_LABEL: &str = "terabox-login";

#[tauri::command]
pub async fn add_terabox(app: AppHandle, cookie: String, label: String) -> Result<Status> {
    let worker = app.clone();
    offload(move || add_terabox_inner(&worker, cookie, label)).await
}

fn add_terabox_inner(app: &AppHandle, cookie: String, label: String) -> Result<Status> {
    let cookie = cookie.trim().to_string();
    if cookie.is_empty() || cookie.len() > 8192 {
        return Err(AppError::from("Paste the TeraBox ndus cookie first."));
    }
    register_terabox(app, cookie, label)
}

fn register_terabox(app: &AppHandle, cookie: String, label: String) -> Result<Status> {
    let state = app.state::<crate::AppState>();
    let engine_path = require_engine(&state)?;
    let config = state.config.clone();

    let name = engine::next_name(&engine_path, &config, "terabox")?;
    engine::create_remote(&engine_path, &config, &name, "terabox", &[("cookie", cookie.as_str())])?;

    let check = engine::run(
        &engine_path,
        &config,
        &[
            "lsf".into(),
            format!("{name}:"),
            "--max-depth".into(),
            "1".into(),
            "--timeout".into(),
            "30s".into(),
        ],
        Duration::from_secs(50),
    );

    match check {
        Ok(output) if output.ok => {}
        Ok(output) => {
            let _ = engine::delete_remote(&engine_path, &config, &name);
            return Err(AppError(engine::friendly_provider_error(
                &output.stderr,
                "TeraBox",
            )));
        }
        Err(error) => {
            let _ = engine::delete_remote(&engine_path, &config, &name);
            return Err(error);
        }
    }

    let label = clean_label(&label, fallback_label("terabox", &name));
    {
        let mut store = lock(&state.store);
        store.accounts.push(Account {
            id: name,
            provider: "terabox".into(),
            label,
            created: now(),
        });
        store.save(&state.store_path)?;
    }
    status_inner(app)
}

#[tauri::command]
pub async fn open_terabox_login(app: AppHandle) -> Result<()> {
    let worker = app.clone();
    offload(move || open_login_window(&worker)).await
}

fn open_login_window(app: &AppHandle) -> Result<()> {
    if let Some(window) = app.get_webview_window(LOGIN_LABEL) {
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }

    let url = tauri::Url::parse("https://www.terabox.com/")
        .map_err(|_| AppError::from("Could not open the TeraBox page."))?;

    tauri::WebviewWindowBuilder::new(app, LOGIN_LABEL, tauri::WebviewUrl::External(url))
        .title("Sign in to TeraBox")
        .inner_size(920.0, 720.0)
        .min_inner_size(640.0, 520.0)
        .center()
        .build()
        .map_err(|error| AppError(format!("Could not open the TeraBox window: {error}")))?;
    Ok(())
}

/// The login window keeps its own WebView2 session, so only the cookie it holds is used.
fn read_ndus(window: &tauri::WebviewWindow) -> Option<String> {
    for page in ["https://www.terabox.com/", "https://1024terabox.com/"] {
        let Ok(url) = page.parse::<tauri::Url>() else {
            continue;
        };
        let Ok(cookies) = window.cookies_for_url(url) else {
            continue;
        };
        for cookie in cookies {
            if cookie.name() == "ndus" {
                let value = cookie.value().trim();
                if !value.is_empty() {
                    return Some(format!("ndus={value}"));
                }
            }
        }
    }
    None
}

#[tauri::command]
pub async fn connect_terabox(app: AppHandle, label: String) -> Result<Status> {
    let worker = app.clone();
    offload(move || connect_terabox_inner(&worker, label)).await
}

fn connect_terabox_inner(app: &AppHandle, label: String) -> Result<Status> {
    let window = app
        .get_webview_window(LOGIN_LABEL)
        .ok_or_else(|| AppError::from("Open the TeraBox sign-in window first."))?;
    let cookie = read_ndus(&window)
        .ok_or_else(|| AppError::from("Sign in to TeraBox first, then press Connect."))?;
    let status = register_terabox(app, cookie, label)?;
    let _ = window.close();
    Ok(status)
}

#[tauri::command]
pub async fn close_terabox_login(app: AppHandle) -> Result<()> {
    if let Some(window) = app.get_webview_window(LOGIN_LABEL) {
        let _ = window.close();
    }
    Ok(())
}

#[tauri::command]
pub async fn cancel_oauth(app: AppHandle) -> Result<()> {
    let state = app.state::<crate::AppState>();
    let slot = lock(&state.oauth);
    if let Some(flag) = slot.as_ref() {
        flag.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
pub async fn mount_account(app: AppHandle, id: String, drive: String) -> Result<Status> {
    let worker = app.clone();
    offload(move || mount_inner(&worker, id, drive)).await
}

fn mount_inner(app: &AppHandle, id: String, drive: String) -> Result<Status> {
    let state = app.state::<crate::AppState>();
    let engine_path = require_engine(&state)?;
    let drive = mounts::normalize_drive(&drive)?;

    let (label, cache_dir, already_mounted) = {
        let store = lock(&state.store);
        let account = store
            .accounts
            .iter()
            .find(|account| account.id == id)
            .ok_or_else(|| AppError::from("That account no longer exists."))?;
        let already_mounted = store.mounts.iter().any(|record| record.remote == id);
        if store.mounts.iter().any(|record| record.drive == drive) {
            return Err(AppError::from("That drive letter is already used by another mount."));
        }
        let cache_root = state
            .config
            .parent()
            .map(|parent| parent.join("cache"))
            .unwrap_or_else(|| PathBuf::from("cache"));
        (account.label.clone(), cache_root.join(&id), already_mounted)
    };

    if already_mounted {
        return status_inner(app);
    }

    if mounts::drive_path(&drive).exists() {
        return Err(AppError::from("That drive letter is already in use. Pick another."));
    }

    let mut record = MountRecord {
        remote: id.clone(),
        drive: drive.clone(),
        port: mounts::free_port(),
        user: "localdrive".into(),
        pass: mounts::random_secret(),
        pid: 0,
        started: now(),
        cache_dir: cache_dir.to_string_lossy().to_string(),
    };

    mounts::start(&engine_path, &state.config, &mut record, &label)?;

    {
        let mut store = lock(&state.store);
        store.mounts.push(record);
        store.save(&state.store_path)?;
    }
    status_inner(app)
}

#[tauri::command]
pub async fn unmount(app: AppHandle, id: String) -> Result<Status> {
    let worker = app.clone();
    offload(move || unmount_inner(&worker, id)).await
}

fn unmount_inner(app: &AppHandle, id: String) -> Result<Status> {
    let state = app.state::<crate::AppState>();
    let record = {
        let store = lock(&state.store);
        store
            .mounts
            .iter()
            .find(|record| record.remote == id)
            .cloned()
    };

    if let Some(record) = record {
        mounts::unmount(&record)?;
        let mut store = lock(&state.store);
        store.mounts.retain(|entry| entry.remote != id);
        store.save(&state.store_path)?;
    }
    status_inner(app)
}

#[tauri::command]
pub async fn remove_account(app: AppHandle, id: String) -> Result<Status> {
    let worker = app.clone();
    offload(move || remove_inner(&worker, id)).await
}

fn remove_inner(app: &AppHandle, id: String) -> Result<Status> {
    let state = app.state::<crate::AppState>();
    let engine_path = require_engine(&state)?;

    {
        let store = lock(&state.store);
        if store.mounts.iter().any(|record| record.remote == id) {
            return Err(AppError::from("Unmount this drive before removing the account."));
        }
    }

    let exists = engine::remote_types(&engine_path, &state.config)
        .map(|remotes| remotes.contains_key(&id))
        .unwrap_or(true);
    if exists {
        engine::delete_remote(&engine_path, &state.config, &id)?;
    }

    {
        let mut store = lock(&state.store);
        store.accounts.retain(|account| account.id != id);
        store.save(&state.store_path)?;
    }
    status_inner(app)
}

#[tauri::command]
pub fn open_drive(drive: String) -> Result<()> {
    let drive = mounts::normalize_drive(&drive)?;
    Command::new("explorer.exe")
        .arg(format!("{drive}:\\"))
        .stdin(std::process::Stdio::null())
        .spawn()
        .map_err(|_| AppError::from("Could not open File Explorer."))?;
    Ok(())
}

#[tauri::command]
pub fn open_url(url: String) -> Result<()> {
    oauth::open_url(&url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_fall_back_to_the_remote_number() {
        assert_eq!(clean_label("  ", fallback_label("drive", "gdrive3")), "Google Drive 3");
        assert_eq!(clean_label("Work", fallback_label("drive", "gdrive1")), "Work");
        assert_eq!(
            clean_label("", fallback_label("terabox", "terabox2")),
            "TeraBox 2"
        );
    }
}
