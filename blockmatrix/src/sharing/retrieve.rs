// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Turn a shard map back into the asset it describes (R6).

use anyhow::{anyhow, bail, Context, Result};
use futures::stream::{FuturesUnordered, StreamExt};
use hypermesh_lib::ContentHash;
use std::future::Future;

use super::shard_files::ShardFiles;
use super::shard_map::ShardMap;
use crate::assets::pipeline::{AssetPipeline, DecryptionKey, Shard, ShardMetadata};
use hypermesh_lib::Why;

/// Shards asked for at the same time.
const AT_ONCE: usize = 4;

/// The largest asset whose size is not known beforehand: a public one of another node. All of it is
/// held in memory.
pub const LARGEST_UNKNOWN: usize = 1024 * 1024 * 1024;

/// A rebuilt asset and where its shards came from.
#[derive(Debug)]
pub struct Retrieved {
    pub data: Vec<u8>,
    pub local_shards: usize,
    pub fetched_shards: usize,
}

/// Rebuild the asset `map` describes from any `k` of its shards.
///
/// Shards on disk are used first; `fetch` is asked only for as many of the
/// others as are still needed. Every shard is checked against its hash, and
/// the result against the asset id, or opened with the asset's key.
pub async fn retrieve<F, Fut>(
    files: &ShardFiles,
    map: &ShardMap,
    key: Option<&DecryptionKey>,
    fetch: F,
) -> Result<Retrieved>
where
    F: Fn(ContentHash) -> Fut,
    Fut: Future<Output = Result<Vec<u8>>>,
{
    if map.shard_metadata.len() != map.shard_hashes.len() {
        bail!("the shard map of {} is inconsistent", map.asset_id);
    }
    let needed = map.shard_metadata.iter().filter(|m| !m.is_parity).count();
    let mut shards = Vec::with_capacity(needed);
    let mut missing = Vec::new();
    for (hash, metadata) in map.shard_hashes.iter().zip(&map.shard_metadata) {
        match files.read_shard(&map.asset_id, hash) {
            Some(data) if shards.len() < needed => shards.push(shard(data, metadata)),
            Some(_) => {}
            None => missing.push((hash, metadata)),
        }
    }
    let local_shards = shards.len();
    fetch_missing(map, needed, &mut shards, missing, &fetch).await?;

    let at_most = match map.original_size {
        0 => LARGEST_UNKNOWN,
        stated => stated,
    };
    let data = AssetPipeline::default()?
        .reconstruct_from_layout(&shards, &map.shard_metadata, key, at_most)
        .context("reconstruct the asset")?;
    // The id of a private asset is no hash of its content, which would tell others what it is.
    // Its key opens nothing but what its owner sealed with it.
    if key.is_none() && blake3::hash(&data).to_hex().as_str() != map.asset_id {
        bail!("the rebuilt data does not match asset {}", map.asset_id);
    }
    Ok(Retrieved {
        data,
        local_shards,
        fetched_shards: shards.len() - local_shards,
    })
}

fn shard(data: Vec<u8>, metadata: &ShardMetadata) -> Shard {
    let metadata = metadata.clone();
    Shard { data, metadata }
}

/// Fetch some of the `missing` shards, a few at once, until there are as many as are `needed`.
async fn fetch_missing<F, Fut>(
    map: &ShardMap,
    needed: usize,
    shards: &mut Vec<Shard>,
    missing: Vec<(&String, &ShardMetadata)>,
    fetch: &F,
) -> Result<()>
where
    F: Fn(ContentHash) -> Fut,
    Fut: Future<Output = Result<Vec<u8>>>,
{
    let mut last_error = None;
    let mut missing = missing.into_iter();
    let mut under_way = FuturesUnordered::new();
    loop {
        while under_way.len() < AT_ONCE.min(needed - shards.len()) {
            let Some((hash, metadata)) = missing.next() else {
                break;
            };
            under_way.push(async move { (fetch_verified(fetch, hash).await, metadata) });
        }
        match under_way.next().await {
            Some((Ok(data), metadata)) => shards.push(shard(data, metadata)),
            Some((Err(e), _)) => last_error = Some(e),
            None => break,
        }
    }
    if shards.len() < needed {
        let have = shards.len();
        let reason = last_error.unwrap_or_else(|| anyhow!("no peer to ask"));
        let reason = Why::NotReachable.says(format!("{reason:#}"));
        return Err(reason.context(format!(
            "asset {} needs {needed} shards and only {have} could be found",
            map.asset_id
        )));
    }
    Ok(())
}

async fn fetch_verified<F, Fut>(fetch: &F, hash: &str) -> Result<Vec<u8>>
where
    F: Fn(ContentHash) -> Fut,
    Fut: Future<Output = Result<Vec<u8>>>,
{
    let mut id = [0u8; 32];
    hex::decode_to_slice(hash, &mut id).with_context(|| format!("shard hash {hash:?}"))?;
    let data = fetch(ContentHash(id)).await?;
    if blake3::hash(&data).as_bytes() != &id {
        bail!("shard {hash} does not match its hash");
    }
    Ok(data)
}

#[cfg(test)]
#[path = "tests/retrieve.rs"]
mod tests;
