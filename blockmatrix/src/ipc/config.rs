// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! TOML-based configuration for HyperMesh nodes.
//!
//! Config file lives at `~/.hypermesh/config.toml` by default. Every field
//! has a sensible default so the file can be absent or partial. A file that
//! cannot be read, or names a setting that does not exist, is an error: taking
//! the defaults instead would start another node than the one asked for.

use crate::catalog::PackagesConfig;
use crate::network::lending::LendConfig;
use crate::payments::PaymentConfig;
use hypermesh_lib::Period;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

fn default_data_dir() -> String {
    "~/.blockmatrix".to_string()
}
fn default_stoq_port() -> u16 {
    9292
}
fn default_privacy() -> String {
    "public".to_string()
}
fn default_log_level() -> String {
    "info".to_string()
}
fn default_gone_after() -> Period {
    Period::hours(24)
}
fn default_mode() -> String {
    "auto".to_string()
}
fn default_gateway_url() -> String {
    "stoq://trust.hypermesh.online".to_string()
}

/// Connection mode for service communication.
#[derive(Debug, Clone, PartialEq)]
pub enum ConnectionMode {
    /// Try FFI -> IPC -> STOQ in order.
    Auto,
    /// Direct library linking.
    Ffi,
    /// Unix socket JSON-RPC to daemon.
    Ipc,
    /// STOQ protocol API.
    Stoq,
}

impl ConnectionMode {
    /// Parse a connection mode from a string. Unknown values default to `Auto`.
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "ffi" => Self::Ffi,
            "ipc" => Self::Ipc,
            "stoq" => Self::Stoq,
            // Legacy: treat "http" as "stoq" for backward compatibility
            "http" => Self::Stoq,
            _ => Self::Auto,
        }
    }
}

/// Service endpoint and connection configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServicesConfig {
    /// Connection mode: "auto" | "ffi" | "ipc" | "stoq".
    /// auto = try FFI -> IPC -> STOQ in order.
    #[serde(default = "default_mode")]
    pub mode: String,

    /// Gateway unified entry point (default: stoq://trust.hypermesh.online).
    #[serde(default = "default_gateway_url")]
    pub gateway_url: String,
}

impl Default for ServicesConfig {
    fn default() -> Self {
        Self {
            mode: default_mode(),
            gateway_url: default_gateway_url(),
        }
    }
}

impl ServicesConfig {
    /// Parse the `mode` field into a [`ConnectionMode`] enum.
    pub fn connection_mode(&self) -> ConnectionMode {
        ConnectionMode::from_str(&self.mode)
    }
}

/// Top-level HyperMesh configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HypermeshConfig {
    #[serde(default)]
    pub node: NodeConfig,
    #[serde(default)]
    pub network: NetworkConfig,
    #[serde(default)]
    pub lend: LendConfig,
    #[serde(default)]
    pub packages: PackagesConfig,
    /// Through whom this node's owner pays and is paid.
    #[serde(default)]
    pub payments: PaymentConfig,
    #[serde(default)]
    pub logging: LoggingConfig,
    #[serde(default)]
    pub services: ServicesConfig,
}

/// Node identity and data directory settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeConfig {
    #[serde(default)]
    pub coord_x: i64,
    #[serde(default)]
    pub coord_y: i64,
    #[serde(default)]
    pub coord_z: i64,
    #[serde(default = "default_data_dir")]
    pub data_dir: String,
}

/// Network and STOQ transport settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetworkConfig {
    #[serde(default = "default_stoq_port")]
    pub stoq_port: u16,
    #[serde(default)]
    pub bootstrap_nodes: Vec<String>,
    #[serde(default = "default_privacy")]
    pub privacy: String,
    #[serde(default)]
    pub reflector: bool,
    /// After so long without an answer a peer counts as gone, and what it kept of this node's
    /// assets is given to others. Only time in which other peers answer is counted.
    #[serde(default = "default_gone_after")]
    pub gone_after: Period,
}

/// Logging settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoggingConfig {
    #[serde(default = "default_log_level")]
    pub level: String,
}

impl Default for HypermeshConfig {
    fn default() -> Self {
        Self {
            node: NodeConfig::default(),
            network: NetworkConfig::default(),
            lend: LendConfig::default(),
            packages: PackagesConfig::default(),
            payments: PaymentConfig::default(),
            logging: LoggingConfig::default(),
            services: ServicesConfig::default(),
        }
    }
}

impl Default for NodeConfig {
    fn default() -> Self {
        Self {
            coord_x: 0,
            coord_y: 0,
            coord_z: 0,
            data_dir: default_data_dir(),
        }
    }
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            stoq_port: default_stoq_port(),
            bootstrap_nodes: Vec::new(),
            privacy: default_privacy(),
            reflector: false,
            gone_after: default_gone_after(),
        }
    }
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: default_log_level(),
        }
    }
}

impl HypermeshConfig {
    /// Default config file path: `~/.hypermesh/config.toml`.
    pub fn default_path() -> PathBuf {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".hypermesh")
            .join("config.toml")
    }

    /// Load config from the default path, or the defaults if there is no file.
    pub fn load() -> Result<Self, String> {
        Self::load_from(&Self::default_path())
    }

    /// Load config from a specific path, or the defaults if there is no file.
    pub fn load_from(path: &Path) -> Result<Self, String> {
        let contents = match std::fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
        };
        toml::from_str(&contents).map_err(|e| format!("{} is not valid: {e}", path.display()))
    }

    /// This config with the setting `key` (`section.name`) changed to `value`.
    pub fn with(&self, key: &str, value: serde_json::Value) -> Result<Self, String> {
        let mut changed =
            serde_json::to_value(self).map_err(|e| format!("failed to serialize config: {e}"))?;
        if get_dotpath(&changed, key).is_none() {
            return Err(format!("there is no setting '{key}'"));
        }
        set_dotpath(&mut changed, key, value)?;
        serde_json::from_value(changed).map_err(|e| format!("'{key}' cannot take that value: {e}"))
    }

    /// Save config to the default path, creating parent directories as needed.
    pub fn save(&self) -> Result<(), String> {
        self.save_to(&Self::default_path())
    }

    /// Save config to a specific path.
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create config directory: {e}"))?;
        }
        let contents =
            toml::to_string_pretty(self).map_err(|e| format!("failed to serialize config: {e}"))?;
        std::fs::write(path, contents).map_err(|e| format!("failed to write config file: {e}"))?;
        Ok(())
    }
}

/// Navigate a `serde_json::Value` using a dot-separated key path.
///
/// Returns `None` if any segment is missing.
pub fn get_dotpath<'a>(value: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    let mut current = value;
    for segment in path.split('.') {
        current = current.get(segment)?;
    }
    Some(current)
}

/// Set a value at a dot-separated key path in a `serde_json::Value`.
///
/// Creates intermediate objects as needed. Returns `Err` if a non-terminal
/// segment is not an object.
pub fn set_dotpath(
    root: &mut serde_json::Value,
    path: &str,
    value: serde_json::Value,
) -> Result<(), String> {
    let segments: Vec<&str> = path.split('.').collect();
    if segments.is_empty() {
        return Err("empty key path".to_string());
    }
    let mut current = root;
    for segment in &segments[..segments.len() - 1] {
        if !current.is_object() {
            return Err(format!("'{segment}' is not an object"));
        }
        current = current
            .as_object_mut()
            .ok_or_else(|| format!("'{segment}' is not an object"))?
            .entry(*segment)
            .or_insert_with(|| serde_json::json!({}));
    }
    let last = segments[segments.len() - 1];
    let obj = current
        .as_object_mut()
        .ok_or_else(|| format!("parent of '{last}' is not an object"))?;
    obj.insert(last.to_string(), value);
    Ok(())
}

#[cfg(test)]
#[path = "tests/config.rs"]
mod tests;
