mod commands;
mod engine;
mod error;
mod mediafire;
mod mounts;
mod oauth;
mod store;
mod tdrive;
mod webdav;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use tauri::Manager;

pub struct AppState {
    pub engine: Option<PathBuf>,
    pub version: Option<String>,
    pub config: PathBuf,
    pub store_path: PathBuf,
    pub store: Mutex<store::Store>,
    pub oauth: Mutex<Option<Arc<AtomicBool>>>,
    /// Running WebDAV bridges for T-Drive mounts, keyed by account id.
    pub bridges: Mutex<std::collections::HashMap<String, webdav::Bridge>>,
}

impl AppState {
    fn new(app: &tauri::AppHandle) -> error::Result<Self> {
        let data_dir = app
            .path()
            .app_data_dir()
            .map_err(|_| error::AppError::from("Could not find the app data folder."))?;
        std::fs::create_dir_all(&data_dir)?;
        let config = engine::ensure_config(&data_dir)?;
        let store_path = data_dir.join("state.json");
        let store = store::Store::load(&store_path);
        let engine = engine::locate();
        let version = engine.as_deref().and_then(engine::version_of);

        Ok(Self {
            engine,
            version,
            config,
            store_path,
            store: Mutex::new(store),
            oauth: Mutex::new(None),
            bridges: Mutex::new(std::collections::HashMap::new()),
        })
    }
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let state = AppState::new(app.handle()).map_err(|error| error.to_string())?;
            app.manage(state);
            commands::restore_bridges(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_status,
            commands::add_oauth,
            commands::add_mega,
            commands::add_s3,
            commands::add_b2,
            commands::add_mediafire,
            commands::add_terabox,
            commands::add_tdrive,
            commands::create_folder,
            commands::rebuild_tdrive,
            commands::delete_tdrive,
            commands::prune_tdrive,
            commands::open_terabox_login,
            commands::connect_terabox,
            commands::close_terabox_login,
            commands::clear_terabox_session,
            commands::cancel_oauth,
            commands::mount_account,
            commands::unmount,
            commands::remove_account,
            commands::list_dir,
            commands::download_file,
            commands::upload_files,
            commands::search_all,
            commands::get_logs,
            commands::open_drive,
            commands::open_url,
        ])
        .run(tauri::generate_context!())
        .expect("error while running LocalDrive");
}
