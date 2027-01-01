// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Where stored assets live on disk: `<dir>/<asset>.json` is the shard map,
//! `<dir>/<asset>/<hash>` the shards.
//!
//! The daemon and the command line read and write the same directory through
//! this one type.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

use super::key_wrap::KeyEnvelope;
use super::shard_map::ShardMap;
use crate::assets::pipeline::ProcessedAsset;
use crate::persistence::replace_file;
use hypermesh_lib::{ContentHash, Why};

/// The shard maps and shards of one data directory.
#[derive(Debug, Clone)]
pub struct ShardFiles {
    dir: PathBuf,
}

impl ShardFiles {
    /// The files under a node's data directory.
    pub fn in_data_dir(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join("shard_maps"),
        }
    }

    /// Whether this directory holds a map for `asset_id`.
    pub fn has_map(&self, asset_id: &str) -> bool {
        self.map_path(asset_id).is_ok_and(|path| path.exists())
    }

    /// Write a processed asset's shards and its map. `envelope` is the asset's
    /// key wrapped for this node, or `None` for an asset stored in the clear.
    pub fn save(
        &self,
        processed: &ProcessedAsset,
        envelope: Option<KeyEnvelope>,
        name: &str,
    ) -> Result<ShardMap> {
        let mut map = ShardMap::describe(processed, envelope);
        map.name = Some(name.to_string());
        for (hash, shard) in map.shard_hashes.iter().zip(&processed.shards) {
            let path = self.shard_path(&map.asset_id, hash)?;
            replace_file(&path, &shard.data)?;
        }
        self.save_map(&map)?;
        Ok(map)
    }

    /// Keep a shard that was fetched, beside the map of the asset it is of.
    pub fn save_shard(&self, asset_id: &str, shard: &ContentHash, data: &[u8]) -> Result<()> {
        replace_file(&self.shard_path(asset_id, &hex::encode(shard.0))?, data)
    }

    /// Write a map alone, for an asset whose shards are held by peers.
    pub fn save_map(&self, map: &ShardMap) -> Result<PathBuf> {
        let path = self.map_path(&map.asset_id)?;
        replace_file(&path, &serde_json::to_vec_pretty(map)?)?;
        Ok(path)
    }

    pub fn load_map(&self, asset_id: &str) -> Result<ShardMap> {
        let path = self.map_path(asset_id)?;
        if !path.exists() {
            let missing = format!("no shard map for asset {asset_id} on this node");
            return Err(Why::NotFound.says(missing));
        }
        let json = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        serde_json::from_slice(&json).with_context(|| format!("parse {}", path.display()))
    }

    /// A shard's bytes, if it is on disk and still matches its hash.
    pub fn read_shard(&self, asset_id: &str, hash: &str) -> Option<Vec<u8>> {
        let data = std::fs::read(self.shard_path(asset_id, hash).ok()?).ok()?;
        (blake3::hash(&data).to_hex().as_str() == hash).then_some(data)
    }

    fn map_path(&self, asset_id: &str) -> Result<PathBuf> {
        Ok(self.dir.join(format!("{}.json", file_name(asset_id)?)))
    }

    fn shard_path(&self, asset_id: &str, hash: &str) -> Result<PathBuf> {
        Ok(self.dir.join(file_name(asset_id)?).join(file_name(hash)?))
    }
}

/// Asset ids and shard hashes arrive from peers and become file names, so
/// anything that could name another directory is refused.
pub(crate) fn file_name(id: &str) -> Result<&str> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if id.is_empty() || id.len() > 128 || !id.chars().all(plain) {
        bail!("not a valid id: {id:?}");
    }
    Ok(id)
}

/// The ids that have a file or a folder in `dir`. None if there is no such folder.
pub(crate) fn ids_in(dir: &Path) -> Result<Vec<String>> {
    let entries = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.with_context(|| format!("read {}", dir.display()))?,
    };
    let mut ids = Vec::new();
    for entry in entries {
        let name = entry?.file_name().into_string();
        ids.extend(name.ok().filter(|name| file_name(name).is_ok()));
    }
    ids.sort();
    Ok(ids)
}

#[cfg(test)]
#[path = "tests/shard_files.rs"]
mod tests;
