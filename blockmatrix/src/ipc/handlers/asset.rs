// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Asset IPC handlers: info, list, register.

use std::sync::Arc;

use crate::assets::core::asset_id::{
    ApplicationDomain, AssetCategory, AssetData, BaseSystemType, NetworkScope,
};
use crate::assets::core::AssetRegistration;
use crate::blockchain::block::{BlockAssetEntry, StoragePointer};
use crate::blockchain::present::{author, is_shareable};
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::RpcError;
use crate::ipc::state::DaemonState;
use crate::sharing::shard_files::ShardFiles;
use hypermesh_lib::Why;
use trustchain::proof_of_state::{StateProof, StateProofOps};

use super::put::{internal, invalid};

/// Register asset-related IPC methods.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    // asset.list — list this node's own assets and those its peers presented
    {
        let s = state.clone();
        handler.register(
            "asset.list",
            Arc::new(move |_params| {
                let s = s.clone();
                Box::pin(async move {
                    let assets = known_entries(&s).await;
                    let files = s.shard_files();
                    let assets: Vec<_> = assets.iter().map(|it| describe(&files, it)).collect();
                    Ok(serde_json::json!({
                        "count": assets.len(),
                        "assets": assets,
                    }))
                })
            }),
        );
    }

    // asset.info — get info about a specific asset by part of its id or content hash
    {
        let s = state.clone();
        handler.register(
            "asset.info",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_asset_info(&params, &s).await })
            }),
        );
    }

    // asset.register — register a new asset on the blockchain
    {
        let s = state.clone();
        handler.register(
            "asset.register",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_asset_register(params, &s).await })
            }),
        );
    }
}

async fn handle_asset_info(
    params: &serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let asset_id = params.get("asset_id").and_then(|v| v.as_str());
    let asset_id = asset_id.ok_or_else(|| invalid("missing 'asset_id' parameter"))?;
    let known = known_entries(state).await;
    let matches: Vec<_> = known
        .iter()
        .filter(|(_, entry)| {
            let hashes = [entry.asset_hash, entry.registration.content_hash];
            hashes.iter().any(|h| hex::encode(h).contains(asset_id))
        })
        .map(|entry| describe_with_holders(state, entry))
        .collect();
    if matches.is_empty() {
        let unknown = format!("asset {asset_id} is not known to this node");
        return Err(Why::NotFound.says(unknown).into());
    }
    Ok(serde_json::json!({ "asset_id": asset_id, "entries": matches }))
}

/// Every asset entry this node holds: those in its own blocks, with the block's
/// index, then the ones it received from peers.
async fn known_entries(state: &DaemonState) -> Vec<(Option<u64>, BlockAssetEntry)> {
    let mut known = Vec::new();
    for index in 0..=state.blockchain.get_height().await {
        if let Some(block) = state.blockchain.get_block(index).await {
            known.extend(block.entries.into_iter().map(|entry| (Some(index), entry)));
        }
    }
    for asset in state.blockchain.received_asset_hashes().await {
        if let Some(lineage) = state.blockchain.received_asset_lineage(&asset).await {
            known.extend(lineage.entries.into_iter().map(|entry| (None, entry)));
        }
    }
    known
}

/// An asset in the words `store` and `asset.write` use for it.
fn describe(
    files: &ShardFiles,
    (block_index, entry): &(Option<u64>, BlockAssetEntry),
) -> serde_json::Value {
    let asset_id = hex::encode(entry.asset_hash);
    // Known of what was stored here or accepted from its owner: the chain has no names.
    let map = files.has_map(&asset_id).then(|| files.load_map(&asset_id));
    let name = map.and_then(|map| map.ok()?.name);
    let registration = &entry.registration;
    let (category, type_name) = match &registration.category {
        AssetCategory::BaseSystem(system) => (format!("{system:?}"), None),
        AssetCategory::Application(domain) => ("Application".into(), Some(&domain.domain_name)),
    };
    let readable = registration.category.is_type_definition()
        || registration.network_scope == NetworkScope::Global;
    let on_network = block_index.is_none() || is_shareable(entry);
    serde_json::json!({
        "asset_id": asset_id,
        "name": name,
        "content_hash": hex::encode(registration.content_hash),
        "owner": author(entry),
        "received": block_index.is_none(),
        "block_index": block_index,
        "category": category,
        "type": type_name,
        "privacy": if readable { "public" } else { "private" },
        "scope": if on_network { "network" } else { "device" },
        "payload": hardware_payload(entry),
    })
}

/// The same, and which node keeps each shard, if the asset is this node's own.
fn describe_with_holders(
    state: &DaemonState,
    known: &(Option<u64>, BlockAssetEntry),
) -> serde_json::Value {
    let mut described = describe(&state.shard_files(), known);
    let record = state.shard_holders().load(&hex::encode(known.1.asset_hash));
    if let Ok(Some(holders)) = record {
        let shards = holders.shards.iter();
        let shards = shards.map(|s| serde_json::json!({ "shard": s.hash, "holder": s.holder }));
        described["shards_kept_by"] = shards.collect();
    }
    described
}

/// What was measured of this machine's CPU, memory, disks, network or GPU. The
/// other entries that carry data (messages, invites) have methods of their own.
fn hardware_payload(entry: &BlockAssetEntry) -> Option<serde_json::Value> {
    use BaseSystemType::{Cpu, Gpu, Memory, Network, Storage};
    let AssetCategory::BaseSystem(Cpu | Gpu | Memory | Storage | Network) =
        entry.registration.category
    else {
        return None;
    };
    match &entry.storage_pointer {
        StoragePointer::Local { path } => serde_json::from_str(path).ok(),
        _ => None,
    }
}

/// Parse a system type name (case-insensitive) into a `BaseSystemType`.
fn parse_system_type(name: &str) -> Result<BaseSystemType, RpcError> {
    match name.to_lowercase().as_str() {
        "cpu" => Ok(BaseSystemType::Cpu),
        "gpu" => Ok(BaseSystemType::Gpu),
        "memory" => Ok(BaseSystemType::Memory),
        "storage" => Ok(BaseSystemType::Storage),
        "network" => Ok(BaseSystemType::Network),
        "container" => Ok(BaseSystemType::Container),
        "economic" => Ok(BaseSystemType::Economic),
        "blockchain" => Ok(BaseSystemType::Blockchain),
        "dns" => Ok(BaseSystemType::Dns),
        "transmission" => Ok(BaseSystemType::Transmission),
        "dashboard" => Ok(BaseSystemType::Dashboard),
        "identity" => Ok(BaseSystemType::Identity),
        "keyrotation" | "key_rotation" => Ok(BaseSystemType::KeyRotation),
        "invitation" => Ok(BaseSystemType::Invitation),
        "message" => Ok(BaseSystemType::Message),
        other => Err(invalid(format!(
            "unknown system type '{other}', use 'application' category for custom types"
        ))),
    }
}

/// Handle the `asset.register` IPC call.
///
/// Required params: `category` ("system"|"application"), `content` (hex-encoded bytes).
/// Optional params: `type_name`, `type_hash` (hex), `metadata` (JSON object).
async fn handle_asset_register(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let text = |name: &str| params.get(name).and_then(|v| v.as_str());
    let category =
        text("category").ok_or_else(|| invalid("category required (system|application)"))?;
    let content =
        text("content").ok_or_else(|| invalid("content required (hex-encoded asset data)"))?;
    let type_name = text("type_name").unwrap_or("Unknown");
    let metadata = params.get("metadata").cloned();
    let metadata = metadata.unwrap_or_else(|| serde_json::json!({}));

    let asset_data = AssetData {
        config: type_name.as_bytes().to_vec(),
        definition: hex::decode(content)
            .map_err(|e| invalid(format!("invalid hex content: {e}")))?,
        metadata: serde_json::to_vec(&metadata).unwrap_or_default(),
    };
    let category = parse_category(category, type_name, text("type_hash").unwrap_or(""))?;
    let registration =
        AssetRegistration::from_asset_data(&asset_data, NetworkScope::Global, category);
    let asset_id = hex::encode(registration.content_hash);

    // Generate a REAL PoS proof from this node's own identity
    // (R1: hardware-assessed, not self-reported).
    let state_proof = StateProof::generate_from_network(&state.node_id)
        .await
        .map_err(|e| internal(format!("state proof generation failed: {e}")))?;
    let recorded = state
        .blockchain
        .register_asset_record(registration, &state_proof);
    let block = recorded
        .await
        .map_err(|e| internal(format!("blockchain registration failed: {e}")))?;
    Ok(serde_json::json!({
        "asset_id": asset_id,
        "block_index": block.index,
        "status": "registered",
    }))
}

/// The category of a new asset; for an application type, `type_hash` or else the hash of its name
/// says which domain it belongs to.
fn parse_category(
    category: &str,
    type_name: &str,
    type_hash: &str,
) -> Result<AssetCategory, RpcError> {
    match category {
        "system" => Ok(AssetCategory::BaseSystem(parse_system_type(type_name)?)),
        "application" => {
            let mut domain_hash = *blake3::hash(type_name.as_bytes()).as_bytes();
            if !type_hash.is_empty() {
                let bytes = hex::decode(type_hash)
                    .map_err(|e| invalid(format!("invalid type_hash hex: {e}")))?;
                let len = bytes.len().min(32);
                domain_hash = [0u8; 32];
                domain_hash[..len].copy_from_slice(&bytes[..len]);
            }
            Ok(AssetCategory::Application(ApplicationDomain {
                domain_name: type_name.to_string(),
                domain_hash,
            }))
        }
        other => Err(invalid(format!(
            "unknown category '{other}', expected 'system' or 'application'"
        ))),
    }
}

#[cfg(test)]
#[path = "tests/asset.rs"]
mod tests;
