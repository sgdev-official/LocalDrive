use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::engine;
use crate::error::{AppError, Result};
use crate::mediafire;
use crate::mounts;
use crate::oauth;
use crate::store::{Account, MountRecord};
use crate::tdrive;
use crate::webdav;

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
pub struct BrowseEntry {
    name: String,
    path: String,
    is_dir: bool,
    size: i64,
    modified: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseListing {
    path: String,
    entries: Vec<BrowseEntry>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadSummary {
    uploaded: usize,
    failed: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    account_id: String,
    label: String,
    provider: String,
    name: String,
    path: String,
    size: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchGroup {
    account_id: String,
    label: String,
    hits: Vec<SearchHit>,
    error: Option<String>,
    truncated: bool,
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
    let prefix = provider_prefix(provider);
    let index = remote.strip_prefix(prefix).unwrap_or("1");
    format!("{} {index}", provider_display(provider))
}

#[derive(Clone, Copy)]
struct Provider {
    id: &'static str,
    kind: &'static str,
    prefix: &'static str,
}

const OAUTH_PROVIDERS: &[Provider] = &[
    Provider {
        id: "drive",
        kind: "drive",
        prefix: "gdrive",
    },
    Provider {
        id: "dropbox",
        kind: "dropbox",
        prefix: "dropbox",
    },
    Provider {
        id: "onedrive",
        kind: "onedrive",
        prefix: "onedrive",
    },
    Provider {
        id: "box",
        kind: "box",
        prefix: "box",
    },
    Provider {
        id: "pcloud",
        kind: "pcloud",
        prefix: "pcloud",
    },
    Provider {
        id: "yandex",
        kind: "yandex",
        prefix: "yandex",
    },
];

fn oauth_provider(id: &str) -> Result<Provider> {
    OAUTH_PROVIDERS
        .iter()
        .copied()
        .find(|provider| provider.id == id)
        .ok_or_else(|| AppError::from("That provider is not supported."))
}

fn provider_display(provider: &str) -> &'static str {
    match provider {
        "drive" => "Google Drive",
        "terabox" => "TeraBox",
        "mega" => "MEGA",
        "dropbox" => "Dropbox",
        "onedrive" => "OneDrive",
        "box" => "Box",
        "pcloud" => "pCloud",
        "yandex" => "Yandex Disk",
        "mediafire" => "MediaFire",
        "tdrive" => "T-Drive",
        "s3" => "S3 storage",
        "b2" => "Backblaze B2",
        _ => "Cloud storage",
    }
}

fn provider_prefix(provider: &str) -> &str {
    match provider {
        "drive" => "gdrive",
        "terabox" => "terabox",
        "mega" => "mega",
        _ => provider,
    }
}

/// Remote paths are relative; dots that climb out of the remote are refused.
fn clean_remote_path(input: &str) -> Result<String> {
    let path = input.replace('\\', "/");
    let path = path.trim_matches('/');
    if path.contains('\0') || path.split('/').any(|part| part == "..") {
        return Err(AppError::from("That folder path is not valid."));
    }
    Ok(path.to_string())
}

fn remote_arg(id: &str, path: &str) -> String {
    if path.is_empty() {
        format!("{id}:")
    } else {
        format!("{id}:{path}")
    }
}

fn account_of(state: &crate::AppState, id: &str) -> Result<Account> {
    let store = lock(&state.store);
    store
        .accounts
        .iter()
        .find(|account| account.id == id)
        .cloned()
        .ok_or_else(|| AppError::from("That account no longer exists."))
}

fn safe_component(input: &str) -> String {
    let cleaned: String = input
        .chars()
        .map(|character| {
            if character.is_control() || matches!(character, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                character
            }
        })
        .take(120)
        .collect();
    let trimmed = cleaned.trim_matches(|character: char| character == ' ' || character == '.');
    if trimmed.is_empty() {
        "_".to_string()
    } else {
        trimmed.to_string()
    }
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
        store.accounts.retain(|account| {
            account.provider == "mediafire"
                || account.provider == "tdrive"
                || remotes.get(&account.id) == Some(&account.provider)
        });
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
pub async fn add_oauth(app: AppHandle, provider: String, label: String) -> Result<Status> {
    let worker = app.clone();
    offload(move || add_oauth_inner(&worker, provider, label)).await
}

fn add_oauth_inner(app: &AppHandle, provider: String, label: String) -> Result<Status> {
    let provider = oauth_provider(&provider)?;
    let state = app.state::<crate::AppState>();
    let engine_path = require_engine(&state)?;
    let config = state.config.clone();
    let name = engine::next_name(&engine_path, &config, provider.prefix)?;

    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let mut slot = lock(&state.oauth);
        if slot.is_some() {
            return Err(AppError::from("A sign-in is already in progress."));
        }
        *slot = Some(cancel.clone());
    }

    let result = (|| -> Result<()> {
        let token = oauth::authorize(&engine_path, &config, app, cancel.clone(), provider.kind)?;
        engine::create_remote(
            &engine_path,
            &config,
            &name,
            provider.kind,
            &[("token", token.as_str())],
        )?;
        Ok(())
    })();

    *lock(&state.oauth) = None;

    if let Err(error) = result {
        let _ = engine::delete_remote(&engine_path, &config, &name);
        oauth::report_error(app, &error.0);
        return Err(error);
    }

    let label = clean_label(&label, fallback_label(provider.id, &name));
    {
        let mut store = lock(&state.store);
        store.accounts.push(Account {
            id: name,
            provider: provider.id.into(),
            label,
            created: now(),
            session: None,
            tdrive: None,
        });
        store.save(&state.store_path)?;
    }
    status_inner(app)
}

#[tauri::command]
pub async fn add_mega(
    app: AppHandle,
    user: String,
    pass: String,
    twofa: String,
    label: String,
) -> Result<Status> {
    let worker = app.clone();
    offload(move || add_mega_inner(&worker, user, pass, twofa, label)).await
}

fn add_mega_inner(
    app: &AppHandle,
    user: String,
    pass: String,
    twofa: String,
    label: String,
) -> Result<Status> {
    let user = user.trim().to_string();
    if user.is_empty() || !user.contains('@') {
        return Err(AppError::from("Enter the email address of your MEGA account."));
    }
    if pass.is_empty() || pass.len() > 512 {
        return Err(AppError::from("Enter your MEGA password."));
    }
    let twofa = twofa.trim().to_string();

    let state = app.state::<crate::AppState>();
    let engine_path = require_engine(&state)?;
    let obscured = engine::obscure_password(&engine_path, &state.config, &pass)?;

    let mut pairs = vec![
        ("user".to_string(), user),
        ("pass".to_string(), obscured),
    ];
    if !twofa.is_empty() {
        pairs.push(("2fa".to_string(), twofa));
    }
    register_keyed_remote(app, "mega", pairs, label)
}

#[tauri::command]
pub async fn add_s3(
    app: AppHandle,
    provider: String,
    access_key: String,
    secret_key: String,
    region: String,
    endpoint: String,
    label: String,
) -> Result<Status> {
    let worker = app.clone();
    offload(move || {
        add_s3_inner(&worker, provider, access_key, secret_key, region, endpoint, label)
    })
    .await
}

fn add_s3_inner(
    app: &AppHandle,
    provider: String,
    access_key: String,
    secret_key: String,
    region: String,
    endpoint: String,
    label: String,
) -> Result<Status> {
    let access_key = access_key.trim().to_string();
    let secret_key = secret_key.trim().to_string();
    if access_key.is_empty() || secret_key.is_empty() {
        return Err(AppError::from(
            "Enter the access key and secret key for the bucket provider.",
        ));
    }

    let (kind, default_region) = match provider.as_str() {
        "aws" => ("AWS", "us-east-1"),
        "r2" => ("Cloudflare", "auto"),
        "b2" => ("Backblaze", "us-west-004"),
        "minio" => ("Minio", "us-east-1"),
        _ => ("Other", "us-east-1"),
    };
    let region = if region.trim().is_empty() {
        default_region.to_string()
    } else {
        region.trim().to_string()
    };
    let endpoint = endpoint.trim().trim_end_matches('/').to_string();
    if matches!(provider.as_str(), "r2" | "other") && endpoint.is_empty() {
        return Err(AppError::from(
            "Enter the endpoint URL, for example https://<account>.r2.cloudflarestorage.com.",
        ));
    }

    let mut pairs = vec![
        ("provider".to_string(), kind.to_string()),
        ("access_key_id".to_string(), access_key),
        ("secret_access_key".to_string(), secret_key),
        ("region".to_string(), region),
    ];
    if !endpoint.is_empty() {
        pairs.push(("endpoint".to_string(), endpoint));
    }
    register_keyed_remote(app, "s3", pairs, label)
}

#[tauri::command]
pub async fn add_b2(app: AppHandle, account: String, key: String, label: String) -> Result<Status> {
    let worker = app.clone();
    offload(move || add_b2_inner(&worker, account, key, label)).await
}

fn add_b2_inner(app: &AppHandle, account: String, key: String, label: String) -> Result<Status> {
    let account = account.trim().to_string();
    let key = key.trim().to_string();
    if account.is_empty() || key.is_empty() {
        return Err(AppError::from(
            "Enter the Backblaze key ID and application key.",
        ));
    }
    let pairs = vec![("account".to_string(), account), ("key".to_string(), key)];
    register_keyed_remote(app, "b2", pairs, label)
}

/// Shared tail for password/key based providers: create, verify, then save.
fn register_keyed_remote(
    app: &AppHandle,
    provider: &'static str,
    pairs: Vec<(String, String)>,
    label: String,
) -> Result<Status> {
    let state = app.state::<crate::AppState>();
    let engine_path = require_engine(&state)?;
    let config = state.config.clone();
    let name = engine::next_name(&engine_path, &config, provider_prefix(provider))?;

    let refs: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    engine::create_remote(&engine_path, &config, &name, provider, &refs)?;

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
                provider_display(provider),
            )));
        }
        Err(error) => {
            let _ = engine::delete_remote(&engine_path, &config, &name);
            return Err(error);
        }
    }

    let label = clean_label(&label, fallback_label(provider, &name));
    {
        let mut store = lock(&state.store);
        store.accounts.push(Account {
            id: name,
            provider: provider.into(),
            label,
            created: now(),
            session: None,
            tdrive: None,
        });
        store.save(&state.store_path)?;
    }
    status_inner(app)
}

#[tauri::command]
pub async fn add_mediafire(
    app: AppHandle,
    email: String,
    password: String,
    label: String,
) -> Result<Status> {
    let worker = app.clone();
    offload(move || add_mediafire_inner(&worker, email, password, label)).await
}

fn add_mediafire_inner(
    app: &AppHandle,
    email: String,
    password: String,
    label: String,
) -> Result<Status> {
    let email = email.trim().to_string();
    if email.is_empty() || !email.contains('@') {
        return Err(AppError::from("Enter the email address of your MediaFire account."));
    }
    if password.is_empty() || password.len() > 512 {
        return Err(AppError::from("Enter your MediaFire password."));
    }

    let state = app.state::<crate::AppState>();
    let session = mediafire::Client::login(&email, &password)?;
    let mut client = mediafire::Client::new(session);
    client.list("")?;

    let name = next_local_name(&state, "mediafire");
    let label = clean_label(&label, fallback_label("mediafire", &name));
    {
        let mut store = lock(&state.store);
        store.accounts.push(Account {
            id: name,
            provider: "mediafire".into(),
            label,
            created: now(),
            session: Some(client.session().clone()),
            tdrive: None,
        });
        store.save(&state.store_path)?;
    }
    status_inner(app)
}

fn tdrive_index_path(state: &crate::AppState, id: &str) -> PathBuf {
    let root = state
        .store_path
        .parent()
        .map(|parent| parent.join("tdrive"))
        .unwrap_or_else(|| PathBuf::from("tdrive"));
    root.join(format!("{id}.sqlite"))
}

fn tdrive_client(account: &Account) -> Result<tdrive::Client> {
    let config = account
        .tdrive
        .clone()
        .ok_or_else(|| AppError::from("Reconnect this T-Drive account."))?;
    tdrive::Client::new(config)
}

/// Best-effort manifest refresh after a mount closes, so the writes rclone
/// flushed last are in the pinned copy.
fn flush_tdrive_manifest(state: &crate::AppState, id: &str) {
    let Ok(account) = account_of(state, id) else {
        return;
    };
    if account.provider != "tdrive" {
        return;
    }
    let Ok(index) = tdrive::Index::open(&tdrive_index_path(state, id)) else {
        return;
    };
    let Ok(client) = tdrive_client(&account) else {
        return;
    };
    let _ = tdrive::sync_manifest(&index, &client);
}

/// T-Drive keeps every stored path lower-case.
fn tdrive_path(input: &str) -> Result<String> {
    Ok(clean_remote_path(input)?.to_lowercase())
}

#[tauri::command]
pub async fn add_tdrive(
    app: AppHandle,
    bot_token: String,
    chat_id: String,
    label: String,
) -> Result<Status> {
    let worker = app.clone();
    offload(move || add_tdrive_inner(&worker, bot_token, chat_id, label)).await
}

fn add_tdrive_inner(
    app: &AppHandle,
    bot_token: String,
    chat_id: String,
    label: String,
) -> Result<Status> {
    let bot_token = bot_token.trim().to_string();
    if bot_token.is_empty() || !bot_token.contains(':') || bot_token.len() > 200 {
        return Err(AppError::from("Paste the bot token from @BotFather."));
    }
    let chat_id = chat_id.trim().to_string();
    let numeric = chat_id.trim_start_matches('-');
    if numeric.is_empty() || !numeric.chars().all(|character| character.is_ascii_digit()) {
        return Err(AppError::from(
            "Enter the numeric chat ID. Send /start to the bot, then copy the ID from @userinfobot.",
        ));
    }

    let config = tdrive::Config {
        bot_token,
        chat_id,
        key: tdrive::new_key(),
    };
    let client = tdrive::Client::new(config.clone())?;
    client.get_me()?;
    client.get_chat()?;

    let state = app.state::<crate::AppState>();
    let name = next_local_name(&state, "tdrive");
    let index_path = tdrive_index_path(&state, &name);
    let index = tdrive::Index::open(&index_path)?;

    // A chat that already holds a manifest is restored before it is re-pinned.
    let _ = tdrive::rebuild(&index, &client);
    tdrive::sync_manifest(&index, &client)?;

    let label = clean_label(&label, fallback_label("tdrive", &name));
    {
        let mut store = lock(&state.store);
        store.accounts.push(Account {
            id: name,
            provider: "tdrive".into(),
            label,
            created: now(),
            session: None,
            tdrive: Some(config),
        });
        store.save(&state.store_path)?;
    }
    status_inner(app)
}

#[tauri::command]
pub async fn create_folder(app: AppHandle, id: String, path: String) -> Result<()> {
    let worker = app.clone();
    offload(move || create_folder_inner(&worker, id, path)).await
}

fn create_folder_inner(app: &AppHandle, id: String, path: String) -> Result<()> {
    let state = app.state::<crate::AppState>();
    let account = account_of(&state, &id)?;
    if account.provider != "tdrive" {
        return Err(AppError::from(
            "New folders are currently supported for T-Drive only.",
        ));
    }
    let path = tdrive_path(&path)?;
    if path.is_empty() {
        return Err(AppError::from("Enter a folder name."));
    }
    let name = tdrive::file_name(&path);
    let marker = format!("{path}/{name}.keep");

    let index_path = tdrive_index_path(&state, &id);
    let index = tdrive::Index::open(&index_path)?;
    if index.get(&path)?.is_some() {
        return Err(AppError::from("A file with that name already exists in this folder."));
    }
    if index.get(&marker)?.is_some() {
        return Ok(());
    }
    index.insert(&tdrive::Record {
        path: marker,
        flags: tdrive::FLAG_KEEP,
        size: 0,
        mtime: now(),
        chunks: Vec::new(),
    })?;

    let client = tdrive_client(&account)?;
    tdrive::sync_manifest(&index, &client)
}

#[tauri::command]
pub async fn rebuild_tdrive(app: AppHandle, id: String) -> Result<usize> {
    let worker = app.clone();
    offload(move || rebuild_tdrive_inner(&worker, id)).await
}

fn rebuild_tdrive_inner(app: &AppHandle, id: String) -> Result<usize> {
    let state = app.state::<crate::AppState>();
    let account = account_of(&state, &id)?;
    if account.provider != "tdrive" {
        return Err(AppError::from("That account is not a T-Drive."));
    }
    let index_path = tdrive_index_path(&state, &id);
    let index = tdrive::Index::open(&index_path)?;
    let client = tdrive_client(&account)?;
    let count = tdrive::rebuild(&index, &client)?;
    // The manifest can list chunks that were deleted by hand; rebuilding is
    // the repair action, so drop those rows while we are here.
    let (_, removed) = tdrive::prune_missing(&index, &client)?;
    if removed > 0 {
        tdrive::sync_manifest(&index, &client)?;
    }
    Ok(count)
}

#[tauri::command]
pub async fn delete_tdrive(app: AppHandle, id: String, path: String) -> Result<()> {
    let worker = app.clone();
    offload(move || delete_tdrive_inner(&worker, id, path)).await
}

fn delete_tdrive_inner(app: &AppHandle, id: String, path: String) -> Result<()> {
    let state = app.state::<crate::AppState>();
    let account = account_of(&state, &id)?;
    if account.provider != "tdrive" {
        return Err(AppError::from("That account is not a T-Drive."));
    }
    let path = tdrive_path(&path)?;
    if path.is_empty() {
        return Err(AppError::from("Choose a file or folder to delete."));
    }

    let index_path = tdrive_index_path(&state, &id);
    let index = tdrive::Index::open(&index_path)?;
    let client = tdrive_client(&account)?;

    match index.get(&path)? {
        Some(record) if record.flags & tdrive::FLAG_KEEP == 0 => {
            tdrive::delete_file(&index, &client, &path)?;
        }
        _ => {
            let removed = tdrive::delete_folder(&index, &client, &path)?;
            if removed == 0 {
                return Err(AppError::from(
                    "That file or folder no longer exists in T-Drive.",
                ));
            }
        }
    }
    tdrive::sync_manifest(&index, &client)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PruneSummary {
    checked: usize,
    removed: usize,
}

#[tauri::command]
pub async fn prune_tdrive(app: AppHandle, id: String) -> Result<PruneSummary> {
    let worker = app.clone();
    offload(move || prune_tdrive_inner(&worker, id)).await
}

fn prune_tdrive_inner(app: &AppHandle, id: String) -> Result<PruneSummary> {
    let state = app.state::<crate::AppState>();
    let account = account_of(&state, &id)?;
    if account.provider != "tdrive" {
        return Err(AppError::from("That account is not a T-Drive."));
    }
    let index_path = tdrive_index_path(&state, &id);
    let index = tdrive::Index::open(&index_path)?;
    let client = tdrive_client(&account)?;
    let (checked, removed) = tdrive::prune_missing(&index, &client)?;
    if removed > 0 {
        tdrive::sync_manifest(&index, &client)?;
    }
    Ok(PruneSummary { checked, removed })
}

fn next_local_name(state: &crate::AppState, prefix: &str) -> String {
    let store = lock(&state.store);
    for index in 1..10_000 {
        let name = format!("{prefix}{index}");
        if !store.accounts.iter().any(|account| account.id == name) {
            return name;
        }
    }
    format!("{prefix}{}", now())
}

/// Runs one MediaFire request and saves the rotated signature key.
fn with_mediafire<T>(
    app: &AppHandle,
    id: &str,
    work: impl FnOnce(&mut mediafire::Client) -> Result<T>,
) -> Result<T> {
    let state = app.state::<crate::AppState>();
    let account = account_of(&state, id)?;
    let session = account
        .session
        .ok_or_else(|| AppError::from("Reconnect this MediaFire account."))?;
    let mut client = mediafire::Client::new(session);
    let result = work(&mut client);
    {
        let mut store = lock(&state.store);
        if let Some(entry) = store.accounts.iter_mut().find(|entry| entry.id == id) {
            entry.session = Some(client.session().clone());
        }
        let _ = store.save(&state.store_path);
    }
    result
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
            session: None,
            tdrive: None,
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
pub async fn clear_terabox_session(app: AppHandle) -> Result<()> {
    let worker = app.clone();
    offload(move || clear_terabox_inner(&worker)).await
}

fn clear_terabox_inner(app: &AppHandle) -> Result<()> {
    if let Some(window) = app.get_webview_window(LOGIN_LABEL) {
        let _ = window.close();
    }
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| AppError::from("Could not reach the LocalDrive window."))?;

    for page in [
        "https://www.terabox.com/",
        "https://1024terabox.com/",
        "https://www.teraboxapp.com/",
    ] {
        let Ok(url) = page.parse::<tauri::Url>() else {
            continue;
        };
        let Ok(cookies) = window.cookies_for_url(url) else {
            continue;
        };
        for cookie in cookies {
            let domain = cookie.domain().unwrap_or("").to_ascii_lowercase();
            let owned = domain.ends_with("terabox.com")
                || domain.ends_with("1024tera.com")
                || domain.ends_with("teraboxapp.com");
            if owned {
                let _ = window.delete_cookie(cookie);
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn list_dir(app: AppHandle, id: String, path: String) -> Result<BrowseListing> {
    let worker = app.clone();
    offload(move || list_dir_inner(&worker, id, path)).await
}

fn list_dir_inner(app: &AppHandle, id: String, path: String) -> Result<BrowseListing> {
    let state = app.state::<crate::AppState>();
    let account = account_of(&state, &id)?;
    let path = clean_remote_path(&path)?;

    if account.provider == "mediafire" {
        return list_mediafire(app, &id, &path);
    }
    if account.provider == "tdrive" {
        return list_tdrive(app, &id, &path.to_lowercase());
    }

    let engine_path = require_engine(&state)?;

    let output = engine::run(
        &engine_path,
        &state.config,
        &[
            "lsjson".into(),
            remote_arg(&id, &path),
            "--max-depth".into(),
            "1".into(),
            "--no-mimetype".into(),
            "--timeout".into(),
            "25s".into(),
        ],
        Duration::from_secs(35),
    )?;

    if !output.ok {
        return Err(AppError(engine::friendly_provider_error(
            &output.stderr,
            provider_display(&account.provider),
        )));
    }

    let parsed: serde_json::Value = serde_json::from_str(output.stdout.trim())?;
    let mut entries = Vec::new();
    if let Some(items) = parsed.as_array() {
        for item in items {
            let Some(name) = item.get("Name").and_then(|value| value.as_str()) else {
                continue;
            };
            entries.push(BrowseEntry {
                name: name.to_string(),
                path: item
                    .get("Path")
                    .and_then(|value| value.as_str())
                    .unwrap_or(name)
                    .to_string(),
                is_dir: item.get("IsDir").and_then(|value| value.as_bool()).unwrap_or(false),
                size: item.get("Size").and_then(|value| value.as_i64()).unwrap_or(0),
                modified: item
                    .get("ModTime")
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_string(),
            });
        }
    }

    entries.sort_by(|left, right| {
        right
            .is_dir
            .cmp(&left.is_dir)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });

    Ok(BrowseListing { path, entries })
}

fn list_mediafire(app: &AppHandle, id: &str, path: &str) -> Result<BrowseListing> {
    let entries = with_mediafire(app, id, |client| client.list(path))?;
    Ok(BrowseListing {
        path: path.to_string(),
        entries: entries
            .into_iter()
            .map(|entry| BrowseEntry {
                name: entry.name.clone(),
                path: if path.is_empty() {
                    entry.name
                } else {
                    format!("{path}/{}", entry.name)
                },
                is_dir: entry.is_dir,
                size: entry.size,
                modified: entry.modified,
            })
            .collect(),
    })
}

fn list_tdrive(app: &AppHandle, id: &str, path: &str) -> Result<BrowseListing> {
    let state = app.state::<crate::AppState>();
    let index = tdrive::Index::open(&tdrive_index_path(&state, id))?;
    let records = index.under(path)?;
    Ok(BrowseListing {
        path: path.to_string(),
        entries: derive_entries(path, records),
    })
}

/// Turns flat records into one folder level. `*.keep` markers are hidden and
/// shown as the folder they mark; a folder's own marker is not a child.
fn derive_entries(path: &str, records: Vec<tdrive::Record>) -> Vec<BrowseEntry> {
    let prefix = if path.is_empty() {
        String::new()
    } else {
        format!("{path}/")
    };
    let base_name = tdrive::file_name(path);

    let mut folders: BTreeMap<String, BrowseEntry> = BTreeMap::new();
    let mut files = Vec::new();

    for record in records {
        let Some(rest) = record.path.strip_prefix(&prefix) else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        if let Some((head, _)) = rest.split_once('/') {
            let folder_path = if path.is_empty() {
                head.to_string()
            } else {
                format!("{path}/{head}")
            };
            folders.entry(head.to_string()).or_insert(BrowseEntry {
                name: head.to_string(),
                path: folder_path,
                is_dir: true,
                size: 0,
                modified: String::new(),
            });
            continue;
        }
        if record.flags & tdrive::FLAG_KEEP != 0 {
            let stem = rest.strip_suffix(".keep").unwrap_or(rest);
            if stem == base_name {
                continue;
            }
            let folder_path = if path.is_empty() {
                stem.to_string()
            } else {
                format!("{path}/{stem}")
            };
            folders.entry(stem.to_string()).or_insert(BrowseEntry {
                name: stem.to_string(),
                path: folder_path,
                is_dir: true,
                size: 0,
                modified: String::new(),
            });
            continue;
        }
        files.push(BrowseEntry {
            name: rest.to_string(),
            path: record.path,
            is_dir: false,
            size: record.size as i64,
            modified: String::new(),
        });
    }

    let mut entries: Vec<BrowseEntry> = folders.into_values().collect();
    entries.extend(files);
    entries.sort_by(|left, right| {
        right
            .is_dir
            .cmp(&left.is_dir)
            .then_with(|| left.name.cmp(&right.name))
    });
    entries
}

#[tauri::command]
pub async fn download_file(app: AppHandle, id: String, path: String) -> Result<String> {
    let worker = app.clone();
    offload(move || download_file_inner(&worker, id, path)).await
}

fn download_file_inner(app: &AppHandle, id: String, path: String) -> Result<String> {
    let state = app.state::<crate::AppState>();
    let account = account_of(&state, &id)?;
    let path = clean_remote_path(&path)?;
    let path = if account.provider == "tdrive" {
        path.to_lowercase()
    } else {
        path
    };
    if path.is_empty() {
        return Err(AppError::from("Choose a file to download."));
    }
    let destination = download_destination(app, &account, &path)?;

    if account.provider == "mediafire" {
        return download_mediafire(app, &account, &path, destination);
    }
    if account.provider == "tdrive" {
        return download_tdrive(app, &account, &path, destination);
    }

    let engine_path = require_engine(&state)?;

    let output = engine::run(
        &engine_path,
        &state.config,
        &[
            "copyto".into(),
            remote_arg(&id, &path),
            destination.to_string_lossy().to_string(),
            "--timeout".into(),
            "5m".into(),
        ],
        Duration::from_secs(900),
    )?;

    if !output.ok {
        return Err(AppError(engine::friendly_provider_error(
            &output.stderr,
            provider_display(&account.provider),
        )));
    }

    let _ = Command::new("explorer.exe")
        .arg(&destination)
        .stdin(std::process::Stdio::null())
        .spawn();

    Ok(destination.to_string_lossy().to_string())
}

fn download_destination(app: &AppHandle, account: &Account, path: &str) -> Result<PathBuf> {
    let segments: Vec<&str> = path.split('/').collect();
    let name = segments.last().copied().unwrap_or("");
    let downloads = app
        .path()
        .download_dir()
        .map_err(|_| AppError::from("Could not find your Downloads folder."))?;
    let mut folder = downloads.join("LocalDrive").join(safe_component(&account.id));
    for segment in &segments[..segments.len().saturating_sub(1)] {
        folder.push(safe_component(segment));
    }
    std::fs::create_dir_all(&folder)?;
    Ok(folder.join(safe_component(name)))
}

fn download_mediafire(
    app: &AppHandle,
    account: &Account,
    path: &str,
    destination: PathBuf,
) -> Result<String> {
    with_mediafire(app, &account.id, |client| {
        let url = client.download_url(path)?;
        client.download_to(&url, &destination)
    })?;
    let _ = Command::new("explorer.exe")
        .arg(&destination)
        .stdin(std::process::Stdio::null())
        .spawn();
    Ok(destination.to_string_lossy().to_string())
}

fn download_tdrive(
    app: &AppHandle,
    account: &Account,
    path: &str,
    destination: PathBuf,
) -> Result<String> {
    let state = app.state::<crate::AppState>();
    let index = tdrive::Index::open(&tdrive_index_path(&state, &account.id))?;
    let client = tdrive_client(account)?;
    let config = account
        .tdrive
        .as_ref()
        .ok_or_else(|| AppError::from("Reconnect this T-Drive account."))?;
    let key = tdrive::cipher(&config.key)?;
    tdrive::download(&index, &client, &key, path, &destination)?;
    let _ = Command::new("explorer.exe")
        .arg(&destination)
        .stdin(std::process::Stdio::null())
        .spawn();
    Ok(destination.to_string_lossy().to_string())
}

#[tauri::command]
pub async fn upload_files(
    app: AppHandle,
    id: String,
    path: String,
    files: Vec<String>,
) -> Result<UploadSummary> {
    let worker = app.clone();
    offload(move || upload_files_inner(&worker, id, path, files)).await
}

fn upload_files_inner(
    app: &AppHandle,
    id: String,
    path: String,
    files: Vec<String>,
) -> Result<UploadSummary> {
    if files.is_empty() {
        return Err(AppError::from("Choose at least one file to upload."));
    }
    if files.len() > 200 {
        return Err(AppError::from("Upload at most 200 files at a time."));
    }

    let state = app.state::<crate::AppState>();
    let account = account_of(&state, &id)?;
    let path = clean_remote_path(&path)?;

    if account.provider == "mediafire" {
        return upload_mediafire(app, &account, &path, files);
    }
    if account.provider == "tdrive" {
        return upload_tdrive(app, &account, &path.to_lowercase(), files);
    }

    let engine_path = require_engine(&state)?;

    let mut summary = UploadSummary {
        uploaded: 0,
        failed: Vec::new(),
    };

    for raw in files {
        let source = PathBuf::from(&raw);
        let Some(name) = source.file_name().and_then(|name| name.to_str()) else {
            summary.failed.push(raw);
            continue;
        };
        if !source.is_file() {
            summary.failed.push(name.to_string());
            continue;
        }

        let target = if path.is_empty() {
            name.to_string()
        } else {
            format!("{path}/{name}")
        };

        let output = engine::run(
            &engine_path,
            &state.config,
            &[
                "copyto".into(),
                source.to_string_lossy().to_string(),
                remote_arg(&id, &target),
                "--timeout".into(),
                "10m".into(),
            ],
            Duration::from_secs(900),
        );

        match output {
            Ok(output) if output.ok => summary.uploaded += 1,
            Ok(output) => summary.failed.push(format!(
                "{name}: {}",
                engine::friendly_provider_error(&output.stderr, provider_display(&account.provider))
            )),
            Err(_) => summary.failed.push(name.to_string()),
        }
    }

    if summary.uploaded == 0 && !summary.failed.is_empty() {
        return Err(AppError(format!(
            "Upload failed. {}",
            summary.failed.first().cloned().unwrap_or_default()
        )));
    }

    Ok(summary)
}

fn upload_mediafire(
    app: &AppHandle,
    account: &Account,
    path: &str,
    files: Vec<String>,
) -> Result<UploadSummary> {
    let mut summary = UploadSummary {
        uploaded: 0,
        failed: Vec::new(),
    };

    for raw in files {
        let source = PathBuf::from(&raw);
        let Some(name) = source.file_name().and_then(|name| name.to_str()).map(str::to_string) else {
            summary.failed.push(raw);
            continue;
        };
        if !source.is_file() {
            summary.failed.push(name);
            continue;
        }
        match with_mediafire(app, &account.id, |client| client.upload(path, &source, &name)) {
            Ok(()) => summary.uploaded += 1,
            Err(error) => summary.failed.push(format!("{name}: {}", error.0)),
        }
    }

    if summary.uploaded == 0 && !summary.failed.is_empty() {
        return Err(AppError(format!(
            "Upload failed. {}",
            summary.failed.first().cloned().unwrap_or_default()
        )));
    }

    Ok(summary)
}

fn upload_tdrive(
    app: &AppHandle,
    account: &Account,
    folder: &str,
    files: Vec<String>,
) -> Result<UploadSummary> {
    let state = app.state::<crate::AppState>();
    let index_path = tdrive_index_path(&state, &account.id);
    let index = tdrive::Index::open(&index_path)?;
    let client = tdrive_client(account)?;
    let config = account
        .tdrive
        .as_ref()
        .ok_or_else(|| AppError::from("Reconnect this T-Drive account."))?;
    let key = tdrive::cipher(&config.key)?;

    let mut summary = UploadSummary {
        uploaded: 0,
        failed: Vec::new(),
    };

    for raw in files {
        let source = PathBuf::from(&raw);
        if !source.is_file() {
            summary.failed.push(raw);
            continue;
        }
        match tdrive::upload(&index, &client, &key, folder, &source) {
            Ok(_) => summary.uploaded += 1,
            Err(error) => {
                let name = source
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(&raw);
                summary.failed.push(format!("{name}: {}", error.0));
            }
        }
    }

    if summary.uploaded > 0 {
        tdrive::sync_manifest(&index, &client)?;
    }
    if summary.uploaded == 0 && !summary.failed.is_empty() {
        return Err(AppError(format!(
            "Upload failed. {}",
            summary.failed.first().cloned().unwrap_or_default()
        )));
    }

    Ok(summary)
}

#[tauri::command]
pub async fn search_all(app: AppHandle, query: String) -> Result<Vec<SearchGroup>> {
    let worker = app.clone();
    offload(move || search_all_inner(&worker, query)).await
}

fn search_all_inner(app: &AppHandle, query: String) -> Result<Vec<SearchGroup>> {
    let query = query.trim().to_string();
    if query.is_empty() || query.chars().count() > 80 {
        return Err(AppError::from("Enter a file name to search for."));
    }

    let state = app.state::<crate::AppState>();
    let engine_path = require_engine(&state)?;
    let config = state.config.clone();
    let accounts = {
        let store = lock(&state.store);
        store.accounts.clone()
    };
    if accounts.is_empty() {
        return Ok(Vec::new());
    }

    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, SearchGroup)>> = Mutex::new(Vec::new());
    let workers = accounts.len().min(4);

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(account) = accounts.get(index) else {
                    break;
                };
                let group = search_account(app, &engine_path, &config, account, &query);
                results
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push((index, group));
            });
        }
    });

    let mut collected = results
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    collected.sort_by_key(|(index, _)| *index);
    Ok(collected.into_iter().map(|(_, group)| group).collect())
}

fn search_account(
    app: &AppHandle,
    engine_path: &Path,
    config: &Path,
    account: &Account,
    query: &str,
) -> SearchGroup {
    let mut group = SearchGroup {
        account_id: account.id.clone(),
        label: account.label.clone(),
        hits: Vec::new(),
        error: None,
        truncated: false,
    };

    if account.provider == "tdrive" {
        match (|| -> Result<Vec<tdrive::Record>> {
            let state = app.state::<crate::AppState>();
            let index = tdrive::Index::open(&tdrive_index_path(&state, &account.id))?;
            index.search(&query.to_lowercase(), 100)
        })() {
            Ok(records) => {
                group.truncated = records.len() >= 100;
                group.hits = records
                    .into_iter()
                    .map(|record| SearchHit {
                        account_id: account.id.clone(),
                        label: account.label.clone(),
                        provider: account.provider.clone(),
                        name: tdrive::file_name(&record.path).to_string(),
                        path: record.path,
                        size: record.size as i64,
                    })
                    .collect();
            }
            Err(error) => group.error = Some(error.0),
        }
        return group;
    }

    if account.provider == "mediafire" {
        match with_mediafire(app, &account.id, |client| client.search(query)) {
            Ok(hits) => {
                group.hits = hits
                    .into_iter()
                    .map(|hit| SearchHit {
                        account_id: account.id.clone(),
                        label: account.label.clone(),
                        provider: account.provider.clone(),
                        path: hit.name.clone(),
                        name: hit.name,
                        size: hit.size,
                    })
                    .collect();
            }
            Err(error) => group.error = Some(error.0),
        }
        return group;
    }

    let output = engine::run(
        engine_path,
        config,
        &[
            "lsjson".into(),
            format!("{}:", account.id),
            "--recursive".into(),
            "--files-only".into(),
            "--ignore-case".into(),
            "--include".into(),
            format!("*{query}*"),
            "--timeout".into(),
            "25s".into(),
        ],
        Duration::from_secs(40),
    );

    let output = match output {
        Ok(output) if output.ok => output,
        Ok(output) => {
            group.error = Some(engine::friendly_provider_error(
                &output.stderr,
                provider_display(&account.provider),
            ));
            return group;
        }
        Err(error) => {
            group.error = Some(error.0);
            return group;
        }
    };

    let parsed: serde_json::Value = match serde_json::from_str(output.stdout.trim()) {
        Ok(value) => value,
        Err(_) => {
            group.error = Some("Could not read the search results.".into());
            return group;
        }
    };

    if let Some(items) = parsed.as_array() {
        for item in items {
            if group.hits.len() >= 100 {
                group.truncated = true;
                break;
            }
            let Some(name) = item.get("Name").and_then(|value| value.as_str()) else {
                continue;
            };
            group.hits.push(SearchHit {
                account_id: account.id.clone(),
                label: account.label.clone(),
                provider: account.provider.clone(),
                name: name.to_string(),
                path: item
                    .get("Path")
                    .and_then(|value| value.as_str())
                    .unwrap_or(name)
                    .to_string(),
                size: item.get("Size").and_then(|value| value.as_i64()).unwrap_or(0),
            });
        }
    }
    group
}

#[tauri::command]
pub async fn get_logs(app: AppHandle, id: String) -> Result<String> {
    let worker = app.clone();
    offload(move || get_logs_inner(&worker, id)).await
}

fn get_logs_inner(app: &AppHandle, id: String) -> Result<String> {
    let state = app.state::<crate::AppState>();
    let account = account_of(&state, &id)?;
    Ok(mounts::read_log(&state.config, &account.id))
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
    let account = account_of(&state, &id)?;
    if account.provider == "mediafire" {
        return Err(AppError::from(
            "MediaFire works inside the dashboard. It has no WebDAV access, so it cannot become a drive letter.",
        ));
    }
    let engine_path = require_engine(&state)?;
    let drive = mounts::normalize_drive(&drive)?;

    let (label, cache_dir, already_mounted) = {
        let store = lock(&state.store);
        let already_mounted = store.mounts.iter().any(|record| record.remote == id);
        if store.mounts.iter().any(|record| record.drive == drive) {
            return Err(AppError::from("That drive letter is already used by another mount."));
        }
        let cache_root = state
            .config
            .parent()
            .map(|parent| parent.join("cache"))
            .unwrap_or_else(|| PathBuf::from("cache"));
        (
            account.label.clone(),
            cache_root.join(&id),
            already_mounted,
        )
    };

    if already_mounted {
        return status_inner(app);
    }

    if mounts::drive_path(&drive).exists() {
        return Err(AppError::from("That drive letter is already in use. Pick another."));
    }

    let is_tdrive = account.provider == "tdrive";
    let mut record = MountRecord {
        remote: id.clone(),
        drive: drive.clone(),
        port: mounts::free_port(),
        bridge_port: if is_tdrive { mounts::free_port() } else { 0 },
        user: "localdrive".into(),
        pass: mounts::random_secret(),
        pid: 0,
        started: now(),
        cache_dir: cache_dir.to_string_lossy().to_string(),
    };

    // T-Drive is served over loopback WebDAV, then mounted like any remote.
    let mut bridge = None;
    let remote = if let Some(config) = account.tdrive.clone() {
        if !is_tdrive {
            return Err(AppError::from("That account has no T-Drive settings."));
        }
        let started = webdav::start(webdav::Setup {
            port: record.bridge_port,
            user: record.user.clone(),
            pass: record.pass.clone(),
            index_path: tdrive_index_path(&state, &id),
            cache_dir: PathBuf::from(&record.cache_dir),
            config,
        })?;
        let spec = format!(
            ":webdav,url='http://127.0.0.1:{}',user={},pass={},vendor=other:",
            record.bridge_port,
            record.user,
            mounts::obscure(&engine_path, &record.pass)?
        );
        // rclone creates the drive letter even when the bridge rejects it, so
        // list the root once before calling the mount good.
        let probe = engine::run(
            &engine_path,
            &state.config,
            &[
                "lsd".into(),
                spec.clone(),
                "--timeout".into(),
                "15s".into(),
                "--retries".into(),
                "1".into(),
            ],
            Duration::from_secs(25),
        )?;
        if !probe.ok {
            return Err(AppError::from(
                "T-Drive's local bridge did not answer. Try mounting again.",
            ));
        }
        bridge = Some(started);
        spec
    } else {
        format!("{id}:")
    };

    mounts::start(&engine_path, &state.config, &mut record, &label, &remote)?;

    if let Some(bridge) = bridge {
        lock(&state.bridges).insert(id.clone(), bridge);
    }

    {
        let mut store = lock(&state.store);
        store.mounts.push(record);
        store.save(&state.store_path)?;
    }
    status_inner(app)
}

/// Restarts loopback WebDAV bridges for T-Drive mounts left running when the
/// app last closed. rclone survives, so the drive heals on the next launch.
pub fn restore_bridges(app: &AppHandle) {
    let state = app.state::<crate::AppState>();
    let pending: Vec<MountRecord> = {
        let store = lock(&state.store);
        store
            .mounts
            .iter()
            .filter(|record| record.bridge_port > 0)
            .cloned()
            .collect()
    };

    for record in pending {
        let id = record.remote.clone();
        let Ok(account) = account_of(&state, &id) else {
            continue;
        };
        let Some(config) = account.tdrive else {
            continue;
        };
        let setup = webdav::Setup {
            port: record.bridge_port,
            user: record.user.clone(),
            pass: record.pass.clone(),
            index_path: tdrive_index_path(&state, &id),
            cache_dir: PathBuf::from(&record.cache_dir),
            config,
        };
        if let Ok(bridge) = webdav::start(setup) {
            lock(&state.bridges).insert(id, bridge);
            continue;
        }
        // Re-binding failed, so the surviving rclone would sit on a drive
        // letter that answers with I/O errors. Drop both so it can remount.
        let _ = mounts::unmount(&record);
        let mut store = lock(&state.store);
        store.mounts.retain(|entry| entry.remote != id);
        let _ = store.save(&state.store_path);
    }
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
        if record.bridge_port > 0 {
            flush_tdrive_manifest(&state, &id);
        }
        if let Some(mut bridge) = lock(&state.bridges).remove(&id) {
            bridge.stop();
        }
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
    let account = account_of(&state, &id)?;

    {
        let store = lock(&state.store);
        if store.mounts.iter().any(|record| record.remote == id) {
            return Err(AppError::from("Unmount this drive before removing the account."));
        }
    }

    if !matches!(account.provider.as_str(), "mediafire" | "tdrive") {
        let engine_path = require_engine(&state)?;
        let exists = engine::remote_types(&engine_path, &state.config)
            .map(|remotes| remotes.contains_key(&id))
            .unwrap_or(true);
        if exists {
            engine::delete_remote(&engine_path, &state.config, &id)?;
        }
    }

    if account.provider == "tdrive" {
        let index_path = tdrive_index_path(&state, &id);
        let _ = std::fs::remove_file(&index_path);
        let _ = std::fs::remove_file(format!("{}-wal", index_path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", index_path.display()));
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
        assert_eq!(fallback_label("s3", "s31"), "S3 storage 1");
        assert_eq!(fallback_label("b2", "b22"), "Backblaze B2 2");
    }

    #[test]
    fn all_oauth_providers_are_known() {
        for provider in ["drive", "dropbox", "onedrive", "box", "pcloud", "yandex"] {
            assert!(oauth_provider(provider).is_ok(), "{provider}");
        }
        assert!(oauth_provider("unknown").is_err());
    }

    #[test]
    fn remote_paths_cannot_climb_out() {
        assert_eq!(clean_remote_path("/a/b/").unwrap(), "a/b");
        assert!(clean_remote_path("../secret").is_err());
        assert!(clean_remote_path("a/../../b").is_err());
        assert!(clean_remote_path("a\0b").is_err());
    }

    #[test]
    fn download_names_are_safe() {
        assert_eq!(safe_component("report:final?.txt"), "report_final_.txt");
        assert_eq!(safe_component("..."), "_");
    }

    #[test]
    fn keep_markers_become_folders_and_hide_themselves() {
        let record = |path: &str, flags: u16| tdrive::Record {
            path: path.into(),
            flags,
            size: if flags & tdrive::FLAG_KEEP != 0 { 0 } else { 12 },
            mtime: 0,
            chunks: Vec::new(),
        };
        let records = vec![
            record("aloo/aloo.keep", tdrive::FLAG_KEEP),
            record("aloo/potol/potol.keep", tdrive::FLAG_KEEP),
            record("aloo/data.bin", tdrive::FLAG_ENCRYPTED),
        ];

        let root = derive_entries("", records.clone());
        assert_eq!(root.len(), 1);
        assert_eq!(root[0].name, "aloo");
        assert!(root[0].is_dir);

        let aloo = derive_entries("aloo", records.clone());
        assert_eq!(
            aloo.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(),
            vec!["potol", "data.bin"]
        );
        assert!(aloo[0].is_dir);
        assert!(!aloo[1].is_dir);

        assert!(derive_entries("aloo/potol", records).iter().all(|entry| !entry.is_dir));
    }
}
