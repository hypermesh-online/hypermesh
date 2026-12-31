// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Store and fetch without a running daemon.
//!
//! Both work on the same files as the daemon, in the node's data directory.
//! With no daemon there is no network: `store` keeps the asset on this device
//! without registering it on the chain, and `fetch` needs enough of the
//! shards on disk.

use anyhow::{anyhow, Context, Result};
use std::path::{Path, PathBuf};

use blockmatrix::assets::pipeline::{Asset, AssetPipeline, PipelineInputMetadata};
use blockmatrix::sharing::key_custody::KeyCustody;
use blockmatrix::sharing::key_desk::KeyDesk;
use blockmatrix::sharing::retrieve::retrieve;
use blockmatrix::sharing::shard_files::ShardFiles;
use hypermesh_lib::{AccessScope, PrivacyMode};

/// Put a file through the asset pipeline and keep its shards on this device.
///
/// A Private asset is encrypted and its key wrapped for this node; Public and
/// Anonymous assets are stored as cleartext shards.
pub async fn run_store(
    path: PathBuf,
    data_dir: &Path,
    node_id: &str,
    privacy_mode: PrivacyMode,
) -> Result<()> {
    let data =
        std::fs::read(&path).with_context(|| format!("failed to read {}", path.display()))?;
    let name = path.file_name().map_or_else(
        || "unnamed".to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let private = privacy_mode.scope == AccessScope::Bounded;
    let keys = KeyCustody::new(data_dir, node_id);
    let asset = Asset {
        id: hex::encode(keys.asset_id(&data, private)?),
        metadata: PipelineInputMetadata {
            name: name.clone(),
            content_type: "application/octet-stream".to_string(),
            size: data.len(),
            created_at: chrono::Utc::now().timestamp(),
            custom: std::collections::HashMap::new(),
        },
        data,
    };
    let processed = AssetPipeline::default()?
        .process_asset_with_privacy(asset, privacy_mode)
        .await
        .context("pipeline processing failed")?;
    let envelope = private
        .then(|| keys.seal(&processed.decryption_key))
        .transpose()?;
    let map = ShardFiles::in_data_dir(data_dir).save(&processed, envelope, &name)?;
    // What the daemon answers, less what it takes a network to know.
    let stored = serde_json::json!({
        "asset_id": map.asset_id,
        "privacy": if map.is_cleartext() { "public" } else { "private" },
        "scope": "device",
        "original_size": map.original_size,
        "shard_count": map.shard_count,
        "shard_hashes": map.shard_hashes,
    });
    println!("{}", serde_json::to_string_pretty(&stored)?);
    Ok(())
}

/// Rebuild an asset from the shards on this device.
pub async fn run_fetch(
    asset_id: &str,
    output: Option<&Path>,
    data_dir: &Path,
    node_id: &str,
) -> Result<()> {
    let files = files_holding(asset_id, data_dir);
    let map = files.load_map(asset_id)?;
    let no_daemon = || anyhow!("no daemon is running to ask other nodes");
    let desk = KeyDesk::new(data_dir, node_id);
    let key = desk.key_for(&map, |_| async { Err(no_daemon()) }).await?;
    let asset = retrieve(&files, &map, key.as_ref(), |_| async { Err(no_daemon()) }).await?;
    match output {
        Some(path) => {
            std::fs::write(path, &asset.data)
                .with_context(|| format!("failed to write {}", path.display()))?;
            println!("Wrote {} bytes to {}", asset.data.len(), path.display());
        }
        None => std::io::Write::write_all(&mut std::io::stdout(), &asset.data)?,
    }
    Ok(())
}

/// Until 2026-12, `store` without a daemon wrote to `~/.hypermesh` whatever the
/// data directory was. Assets stored then are still read from there.
fn files_holding(asset_id: &str, data_dir: &Path) -> ShardFiles {
    let files = ShardFiles::in_data_dir(data_dir);
    if files.has_map(asset_id) {
        return files;
    }
    dirs::home_dir()
        .map(|home| ShardFiles::in_data_dir(&home.join(".hypermesh")))
        .filter(|former| former.has_map(asset_id))
        .unwrap_or(files)
}
