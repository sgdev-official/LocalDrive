use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{AppError, Result};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub provider: String,
    pub label: String,
    pub created: u64,
    /// Present only for providers LocalDrive talks to directly, such as MediaFire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<crate::mediafire::Session>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tdrive: Option<crate::tdrive::Config>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MountRecord {
    pub remote: String,
    pub drive: String,
    pub port: u16,
    /// Loopback WebDAV port for T-Drive mounts; zero for rclone remotes.
    #[serde(default)]
    pub bridge_port: u16,
    pub user: String,
    pub pass: String,
    pub pid: u32,
    pub started: u64,
    pub cache_dir: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub accounts: Vec<Account>,
    #[serde(default)]
    pub mounts: Vec<MountRecord>,
}

impl Store {
    pub fn load(path: &Path) -> Store {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)?;
        std::fs::write(path, text).map_err(|error| AppError(format!("Could not save settings: {error}")))
    }
}
