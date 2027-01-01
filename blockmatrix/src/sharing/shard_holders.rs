// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Which node keeps which shard of the assets this node stored for the network:
//! `<data>/shard_holders/<asset>.json`.
//!
//! The chain says what an asset is made of, which does not change. Who keeps it does, and is
//! nobody's business but the owner's, so it is written down here only.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::shard_files::file_name;
use crate::persistence::replace_file;

/// Who keeps the shards of one asset, in the order of its shard map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Holders {
    pub private: bool,
    pub shards: Vec<KeptShard>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KeptShard {
    pub hash: String,
    /// The node that keeps it, besides the owner.
    pub holder: Option<String>,
    /// Nodes that kept it once and have not been told yet that they need not.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub former: BTreeSet<String>,
}

impl KeptShard {
    /// `node` has it now.
    pub fn given_to(&mut self, node: &str) {
        self.former.remove(node);
        self.holder = Some(node.to_string());
    }

    /// Its holder is not counted on any more, although it may still have it.
    pub fn leave_holder(&mut self) {
        self.former.extend(self.holder.take());
    }
}

impl Holders {
    /// Shards that only the owner has.
    pub fn nobody(private: bool, hashes: &[String]) -> Self {
        let shard = |hash: &String| KeptShard {
            hash: hash.clone(),
            ..KeptShard::default()
        };
        Self {
            private,
            shards: hashes.iter().map(shard).collect(),
        }
    }
}

/// The records of one data directory.
#[derive(Debug, Clone)]
pub struct ShardHolders {
    dir: PathBuf,
}

impl ShardHolders {
    pub fn in_data_dir(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join("shard_holders"),
        }
    }

    pub fn save(&self, asset_id: &str, holders: &Holders) -> Result<()> {
        replace_file(&self.path(asset_id)?, &serde_json::to_vec(holders)?)
    }

    /// The record of an asset; none if this node did not store it for the network.
    pub fn load(&self, asset_id: &str) -> Result<Option<Holders>> {
        let path = self.path(asset_id)?;
        let json = match std::fs::read(&path) {
            Ok(json) => json,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
        };
        let holders = serde_json::from_slice(&json);
        holders
            .map(Some)
            .with_context(|| format!("{} is damaged", path.display()))
    }

    /// The assets there are records of.
    pub fn assets(&self) -> Vec<String> {
        let Ok(files) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let names = files.flatten().filter_map(|file| {
            let name = file.file_name().into_string().ok()?;
            Some(name.strip_suffix(".json")?.to_string())
        });
        names.collect()
    }

    fn path(&self, asset_id: &str) -> Result<PathBuf> {
        Ok(self.dir.join(format!("{}.json", file_name(asset_id)?)))
    }
}

#[cfg(test)]
#[path = "tests/shard_holders.rs"]
mod tests;
