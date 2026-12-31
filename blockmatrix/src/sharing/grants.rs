// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Which nodes may have the key to which of our assets, and for how long each
//! time they ask.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

use super::shard_files::{file_name, ids_in};
use crate::persistence::replace_file;

/// How long a handed-over key is valid unless the owner says otherwise.
pub const DEFAULT_VALID_SECS: u64 = 24 * 60 * 60;

/// `node` may have the key to `asset_id`, `valid_secs` at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub asset_id: String,
    pub node: String,
    pub valid_secs: u64,
}

/// One small file per share, `<dir>/<asset>/<node>`, holding the seconds.
#[derive(Debug, Clone)]
pub struct Grants {
    dir: PathBuf,
}

impl Grants {
    pub fn in_data_dir(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join("grants"),
        }
    }

    /// Let `node` have the key to `asset_id`, `valid_secs` at a time.
    pub fn allow(&self, asset_id: &str, node: &str, valid_secs: u64) -> Result<()> {
        replace_file(
            &self.path(asset_id, node)?,
            valid_secs.to_string().as_bytes(),
        )
    }

    /// Stop handing `node` the key. Returns whether it could have it before.
    ///
    /// A key it already holds stays usable until that one expires.
    pub fn revoke(&self, asset_id: &str, node: &str) -> Result<bool> {
        match std::fs::remove_file(self.path(asset_id, node)?) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e).context("revoke the share"),
        }
    }

    /// Who may have the key to what: to `asset_id`, or to any of our assets.
    pub fn list(&self, asset_id: Option<&str>) -> Result<Vec<Grant>> {
        let assets = match asset_id {
            Some(asset_id) => vec![file_name(asset_id)?.to_string()],
            None => ids_in(&self.dir)?,
        };
        let mut grants = Vec::new();
        for asset_id in assets {
            for node in ids_in(&self.dir.join(&asset_id))? {
                // One that cannot be read gives nobody the key either.
                let valid_secs = self.valid_secs(&asset_id, &node);
                grants.extend(valid_secs.map(|valid_secs| Grant {
                    asset_id: asset_id.clone(),
                    node,
                    valid_secs,
                }));
            }
        }
        Ok(grants)
    }

    /// For how long `node` may have the key, or `None` if it may not.
    pub fn valid_secs(&self, asset_id: &str, node: &str) -> Option<u64> {
        let path = self.path(asset_id, node).ok()?;
        std::fs::read_to_string(path).ok()?.trim().parse().ok()
    }

    fn path(&self, asset_id: &str, node: &str) -> Result<PathBuf> {
        Ok(self.dir.join(file_name(asset_id)?).join(file_name(node)?))
    }
}

#[cfg(test)]
#[path = "tests/grants.rs"]
mod tests;
