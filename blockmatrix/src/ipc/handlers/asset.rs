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
use crate::ipc::protocol::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use crate::ipc::state::DaemonState;
use trustchain::proof_of_state::StateProof;
use trustchain::proof_of_state::StateProofOps;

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
                    let assets: Vec<_> = assets.iter().map(describe).collect();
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
                Box::pin(async move {
                    let asset_id = params
                        .get("asset_id")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| RpcError {
                            code: INVALID_PARAMS,
                            message: "missing 'asset_id' parameter".into(),
                            data: None,
                        })?
                        .to_string();

                    let known = known_entries(&s).await;
                    let matches: Vec<_> = known
                        .iter()
                        .map(|entry| describe_with_holders(&s, entry))
                        .filter(|found| {
                            ["asset_id", "content_hash"].iter().any(|name| {
                                found[name].as_str().is_some_and(|h| h.contains(&asset_id))
                            })
                        })
                        .collect();

                    if matches.is_empty() {
                        Ok(serde_json::json!({
                            "asset_id": asset_id,
                            "found": false,
                        }))
                    } else {
                        Ok(serde_json::json!({
                            "asset_id": asset_id,
                            "found": true,
                            "entries": matches,
                        }))
                    }
                })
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
fn describe((block_index, entry): &(Option<u64>, BlockAssetEntry)) -> serde_json::Value {
    let registration = &entry.registration;
    let (category, type_name) = match &registration.category {
        AssetCategory::BaseSystem(system) => (format!("{system:?}"), None),
        AssetCategory::Application(domain) => ("Application".into(), Some(&domain.domain_name)),
    };
    let readable = registration.category.is_type_definition()
        || registration.network_scope == NetworkScope::Global;
    let on_network = block_index.is_none() || is_shareable(entry);
    serde_json::json!({
        "asset_id": hex::encode(entry.asset_hash),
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
    let mut described = describe(known);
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
        other => Err(RpcError {
            code: INVALID_PARAMS,
            message: format!(
                "unknown system type '{other}', use 'application' category for custom types"
            ),
            data: None,
        }),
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
    let category = params
        .get("category")
        .and_then(|v| v.as_str())
        .ok_or_else(|| RpcError {
            code: INVALID_PARAMS,
            message: "category required (system|application)".into(),
            data: None,
        })?;

    let content = params
        .get("content")
        .and_then(|v| v.as_str())
        .ok_or_else(|| RpcError {
            code: INVALID_PARAMS,
            message: "content required (hex-encoded asset data)".into(),
            data: None,
        })?;

    let type_name = params
        .get("type_name")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown");
    let type_hash = params
        .get("type_hash")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let metadata_val = params
        .get("metadata")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));

    let content_bytes = hex::decode(content).map_err(|e| RpcError {
        code: INVALID_PARAMS,
        message: format!("invalid hex content: {e}"),
        data: None,
    })?;

    let asset_data = AssetData {
        config: type_name.as_bytes().to_vec(),
        definition: content_bytes.clone(),
        metadata: serde_json::to_vec(&metadata_val).unwrap_or_default(),
    };

    let asset_category = match category {
        "system" => {
            let base_type = parse_system_type(type_name)?;
            AssetCategory::BaseSystem(base_type)
        }
        "application" => {
            let domain_hash = if type_hash.is_empty() {
                *blake3::hash(type_name.as_bytes()).as_bytes()
            } else {
                let bytes = hex::decode(type_hash).map_err(|e| RpcError {
                    code: INVALID_PARAMS,
                    message: format!("invalid type_hash hex: {e}"),
                    data: None,
                })?;
                let mut h = [0u8; 32];
                let len = bytes.len().min(32);
                h[..len].copy_from_slice(&bytes[..len]);
                h
            };
            AssetCategory::Application(ApplicationDomain {
                domain_name: type_name.to_string(),
                domain_hash,
            })
        }
        other => {
            return Err(RpcError {
                code: INVALID_PARAMS,
                message: format!("unknown category '{other}', expected 'system' or 'application'"),
                data: None,
            });
        }
    };

    let registration =
        AssetRegistration::from_asset_data(&asset_data, NetworkScope::Global, asset_category);

    let content_hash_hex = hex::encode(registration.content_hash);

    // Generate a REAL PoS proof from this node's own identity
    // (R1: hardware-assessed, not self-reported).
    let state_proof = StateProof::generate_from_network(&state.node_id)
        .await
        .map_err(|e| RpcError {
            code: INTERNAL_ERROR,
            message: format!("state proof generation failed: {e}"),
            data: None,
        })?;

    match state
        .blockchain
        .register_asset_record(registration, &state_proof)
        .await
    {
        Ok(block) => Ok(serde_json::json!({
            "asset_id": content_hash_hex,
            "block_index": block.index,
            "status": "registered",
        })),
        Err(e) => Err(RpcError {
            code: INTERNAL_ERROR,
            message: format!("blockchain registration failed: {e}"),
            data: None,
        }),
    }
}

#[cfg(test)]
#[path = "tests/asset.rs"]
mod tests;
