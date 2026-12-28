// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Keys to other nodes' assets, kept only for as long as they are valid.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tracing::{info, warn};

use super::key_wrap::KeyEnvelope;
use super::shard_files::file_name;
use crate::persistence::replace_file;

/// A key wrapped for this node, and the Unix second it stops being valid.
#[derive(Debug, Serialize, Deserialize)]
struct LentKey {
    expires_at: u64,
    envelope: KeyEnvelope,
}

/// One file per asset: `<dir>/<asset>.json`.
#[derive(Debug, Clone)]
pub struct LentKeys {
    dir: PathBuf,
}

impl LentKeys {
    pub fn in_data_dir(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join("lent_keys"),
        }
    }

    pub fn put(&self, asset_id: &str, envelope: KeyEnvelope, expires_at: u64) -> Result<()> {
        let lent = LentKey {
            expires_at,
            envelope,
        };
        replace_file(&self.path(asset_id)?, &serde_json::to_vec(&lent)?)
    }

    /// The key to `asset_id`, if it is still valid at `now`. An expired one is
    /// deleted.
    pub fn get(&self, asset_id: &str, now: u64) -> Option<KeyEnvelope> {
        valid_key(&self.path(asset_id).ok()?, now)
    }

    /// Delete every key that has expired, whether or not anyone asks for it.
    pub fn expire(&self, now: u64) {
        let Ok(files) = std::fs::read_dir(&self.dir) else {
            return; // Nothing was ever lent to this node.
        };
        for file in files.flatten() {
            valid_key(&file.path(), now);
        }
    }

    fn path(&self, asset_id: &str) -> Result<PathBuf> {
        Ok(self.dir.join(format!("{}.json", file_name(asset_id)?)))
    }
}

fn valid_key(path: &Path, now: u64) -> Option<KeyEnvelope> {
    let lent: LentKey = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    if now < lent.expires_at {
        return Some(lent.envelope);
    }
    match std::fs::remove_file(path) {
        Ok(()) => info!("Deleted the expired key {}", path.display()),
        Err(e) => warn!("Could not delete the expired key {}: {e}", path.display()),
    }
    None
}

#[cfg(test)]
#[path = "tests/lent_keys.rs"]
mod tests;
