use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::constants::DEFAULT_MCP_PORT;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Type)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    Fr,
    En,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Type)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Light,
    Dark,
    System,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Type)]
pub struct Config {
    pub db_path: PathBuf,
    pub language: Language,
    pub theme: Theme,
    pub password_enabled: bool,
    /// Whether biometric (Touch ID) unlock is enabled. macOS only; requires password protection.
    #[serde(default)]
    pub biometric_enabled: bool,
    #[serde(default)]
    pub user_name: Option<String>,
    /// Whether the in-process MCP server is allowed to run (while the DB is open).
    #[serde(default)]
    pub mcp_enabled: bool,
    /// Port the MCP server binds to on 127.0.0.1.
    #[serde(default = "default_mcp_port")]
    pub mcp_port: u16,
}

/// Serde default for `Config::mcp_port` (matching `DEFAULT_MCP_PORT`).
fn default_mcp_port() -> u16 {
    DEFAULT_MCP_PORT
}

/// First-run input. `db_path` is optional so it can default to the OS app-data dir.
#[derive(Deserialize, Debug, Type)]
pub struct ConfigInput {
    pub db_path: Option<PathBuf>,
    pub language: Option<Language>,
    pub theme: Option<Theme>,
    pub user_name: Option<String>,
}

/// Partial update; `None` fields are left unchanged.
#[derive(Deserialize, Debug, Type)]
pub struct ConfigUpdate {
    pub db_path: Option<PathBuf>,
    pub language: Option<Language>,
    pub theme: Option<Theme>,
    pub user_name: Option<String>,
}

/// Pure, Tauri-free store for the local config file.
pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Read and parse the config.
    /// `Ok(None)` when the file is absent (first run); `Err` on IO failure or corrupt JSON; `Ok(Some(config))` when valid.
    pub fn load(&self) -> Result<Option<Config>, io::Error> {
        let data = match fs::read_to_string(&self.path) {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        serde_json::from_str(&data)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// First-run write. `db_path` defaults to `default_db_path` when omitted.
    pub fn create(&self, input: ConfigInput, default_db_path: PathBuf) -> Result<Config, io::Error> {
        let config = Config {
            db_path: input.db_path.unwrap_or(default_db_path),
            language: input.language.unwrap_or(Language::En),
            theme: input.theme.unwrap_or(Theme::System),
            password_enabled: false,
            biometric_enabled: false,
            user_name: input.user_name,
            mcp_enabled: false,
            mcp_port: DEFAULT_MCP_PORT,
        };
        self.save(&config)?;
        Ok(config)
    }

    /// Read, apply a partial update, and write back.
    pub fn update(&self, partial: ConfigUpdate) -> Result<Config, io::Error> {
        let mut config = self
            .load()?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "config file not found"))?;
        if let Some(db_path) = partial.db_path {
            config.db_path = db_path;
        }
        if let Some(language) = partial.language {
            config.language = language;
        }
        if let Some(theme) = partial.theme {
            config.theme = theme;
        }
        if let Some(user_name) = partial.user_name {
            config.user_name = Some(user_name);
        }
        self.save(&config)?;
        Ok(config)
    }

    /// Toggle the `password_enabled` flag (used by the password commands).
    pub fn set_password_enabled(&self, enabled: bool) -> Result<(), io::Error> {
        let mut config = self
            .load()?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "config file not found"))?;
        config.password_enabled = enabled;
        self.save(&config)
    }

    /// Toggle the `biometric_enabled` flag (used by the biometric commands).
    pub fn set_biometric_enabled(&self, enabled: bool) -> Result<(), io::Error> {
        let mut config = self
            .load()?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "config file not found"))?;
        config.biometric_enabled = enabled;
        self.save(&config)
    }

    /// Toggle the `mcp_enabled` flag (used by the MCP commands).
    pub fn set_mcp_enabled(&self, enabled: bool) -> Result<(), io::Error> {
        let mut config = self
            .load()?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "config file not found"))?;
        config.mcp_enabled = enabled;
        self.save(&config)
    }

    /// Set the MCP server port (used by the MCP commands).
    pub fn set_mcp_port(&self, port: u16) -> Result<(), io::Error> {
        let mut config = self
            .load()?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "config file not found"))?;
        config.mcp_port = port;
        self.save(&config)
    }

    /// Atomic write: temp file in the same dir, then rename over the target.
    pub fn save(&self, config: &Config) -> Result<(), io::Error> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let data = serde_json::to_string_pretty(config).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, data)?;
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}
