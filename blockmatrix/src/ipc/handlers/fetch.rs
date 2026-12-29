// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Fetch IPC handler: rebuild an asset this node stored, was given, or learned
//! of from a peer.

use std::path::Path;
use std::sync::Arc;

use anyhow::{anyhow, Context};
use base64::Engine;

use super::shard::ShardSources;
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use crate::ipc::state::DaemonState;
use crate::sharing::retrieve::{retrieve, Retrieved};
use crate::sharing::shard_map::ShardMap;

/// The largest asset that is returned in the reply itself.
const MAX_INLINE: usize = 1024 * 1024;

/// Register the `fetch` IPC method.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    let s = state.clone();
    handler.register(
        "fetch",
        Arc::new(move |params| {
            let s = s.clone();
            Box::pin(async move { handle_fetch(params, &s).await })
        }),
    );
}

/// Params:
///   - `asset_id` (string, required)
///   - `output` (string, optional): absolute path to write the asset to.
///     Without it the reply carries the asset as `data` (base64), up to 1 MiB.
async fn handle_fetch(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let invalid = |message: &str| rpc_err(INVALID_PARAMS, message.to_string());
    let asset_id = params["asset_id"]
        .as_str()
        .ok_or_else(|| invalid("missing 'asset_id' parameter"))?;
    let output = params["output"].as_str().map(Path::new);
    // The daemon's working directory is not the caller's.
    if output.is_some_and(|path| !path.is_absolute()) {
        return Err(invalid("'output' must be an absolute path"));
    }

    let asset = fetch_asset(state, asset_id)
        .await
        .map_err(|e| rpc_err(INTERNAL_ERROR, format!("{e:#}")))?;
    let size = asset.data.len();
    let data = match output {
        Some(path) => {
            std::fs::write(path, &asset.data)
                .map_err(|e| rpc_err(INTERNAL_ERROR, format!("write {}: {e}", path.display())))?;
            None
        }
        None if size > MAX_INLINE => {
            let message = format!("the asset has {size} bytes: name an 'output' file for it");
            return Err(invalid(&message));
        }
        None => Some(base64::engine::general_purpose::STANDARD.encode(&asset.data)),
    };
    Ok(serde_json::json!({
        "asset_id": asset_id,
        "size": size,
        "output": params["output"],
        "data": data,
        "local_shards": asset.local_shards,
        "fetched_shards": asset.fetched_shards,
    }))
}

pub(super) async fn fetch_asset(state: &DaemonState, asset_id: &str) -> anyhow::Result<Retrieved> {
    let files = state.shard_files();
    let map = if files.has_map(asset_id) {
        files.load_map(asset_id)?
    } else {
        match map_from_chain(state, asset_id).await {
            Ok(map) => map,
            Err(e) => return Err(invited(state, asset_id).await.unwrap_or(e)),
        }
    };
    let desk = state.key_desk();
    let key = desk
        .key_for(&map, |request| state.ask_owner(request))
        .await?;
    let sources = ShardSources::of(state, map.shard_ids()?);
    let sources = &sources;
    let obtain = |shard| async move { Ok(sources.obtain(shard).await?.data) };
    retrieve(&files, &map, key.as_ref(), obtain).await
}

/// That the asset was shared with this node, and only waits to be accepted.
async fn invited(state: &DaemonState, asset_id: &str) -> Option<anyhow::Error> {
    let invites = state.inbox_store.as_ref()?.list().await;
    let invite = invites.into_iter().find(|it| it.asset_id == asset_id)?;
    let accept = format!("hypermesh share accept {}", invite.invite_id);
    Some(anyhow!(
        "it was shared with you and waits to be accepted: `{accept}`"
    ))
}

/// The map of an asset known only from the chain a peer presented.
async fn map_from_chain(state: &DaemonState, asset_id: &str) -> anyhow::Result<ShardMap> {
    let mut hash = [0u8; 32];
    hex::decode_to_slice(asset_id, &mut hash)
        .with_context(|| format!("{asset_id:?} is not an asset id"))?;
    let known = state.blockchain.asset_lineage(&hash).await;
    let newest = known.entries.last();
    ShardMap::from_chain(
        newest.ok_or_else(|| anyhow!("asset {asset_id} is not known to this node"))?,
    )
}

fn rpc_err(code: i64, message: String) -> RpcError {
    RpcError {
        code,
        message,
        data: None,
    }
}

#[cfg(test)]
#[path = "tests/fetch.rs"]
mod tests;
