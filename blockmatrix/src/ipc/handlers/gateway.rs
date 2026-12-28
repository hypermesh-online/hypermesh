// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Gateway IPC handlers: transfer, status, list.
//!
//! Exposes cross-scope asset transfer operations over JSON-RPC 2.0.

use std::sync::Arc;

use hypermesh_lib::BlockchainScope;

use crate::gateway::GatewayManager;
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use crate::ipc::state::DaemonState;
use trustchain::proof_of_state::StateProofOps;

/// Parse a scope string ("device" or "network") into a `BlockchainScope`.
fn parse_scope(s: &str) -> Result<BlockchainScope, RpcError> {
    match s.to_lowercase().as_str() {
        "device" => Ok(BlockchainScope::Device),
        "network" => Ok(BlockchainScope::Network),
        other => Err(RpcError {
            code: INVALID_PARAMS,
            message: format!("invalid scope '{}': expected 'device' or 'network'", other),
            data: None,
        }),
    }
}

/// Register gateway-related IPC methods.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    // GatewayManager is now wired to the node's BlockMatrix container so that
    // transfer lock/confirm/release entries are written as blocks.

    // gateway.transfer -- initiate a cross-scope asset transfer
    {
        let blockchain = state.blockchain.clone();
        handler.register(
            "gateway.transfer",
            Arc::new(move |params| {
                let bc = blockchain.clone();
                Box::pin(async move {
                    let asset_id_str =
                        params
                            .get("asset_id")
                            .and_then(|v| v.as_str())
                            .ok_or_else(|| RpcError {
                                code: INVALID_PARAMS,
                                message: "missing or invalid 'asset_id' parameter".into(),
                                data: None,
                            })?;

                    let source_scope = params
                        .get("source_scope")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| RpcError {
                            code: INVALID_PARAMS,
                            message: "missing or invalid 'source_scope' parameter".into(),
                            data: None,
                        })?;

                    let target_scope = params
                        .get("target_scope")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| RpcError {
                            code: INVALID_PARAMS,
                            message: "missing or invalid 'target_scope' parameter".into(),
                            data: None,
                        })?;

                    let from = parse_scope(source_scope)?;
                    let to = parse_scope(target_scope)?;
                    let asset_id = hypermesh_lib::AssetId::from(asset_id_str);

                    let gw = GatewayManager::with_blockchain(bc);
                    match gw.transfer_asset(asset_id, from, to).await {
                        Ok(transfer_id) => Ok(serde_json::json!({
                            "transfer_id": transfer_id,
                            "status": "pending",
                        })),
                        Err(e) => Err(RpcError {
                            code: INTERNAL_ERROR,
                            message: format!("transfer failed: {e}"),
                            data: None,
                        }),
                    }
                })
            }),
        );
    }

    // gateway.status -- get the status of a transfer by ID
    {
        handler.register(
            "gateway.status",
            Arc::new(move |params| {
                Box::pin(async move {
                    let transfer_id = params
                        .get("transfer_id")
                        .and_then(|v| v.as_str())
                        .ok_or_else(|| RpcError {
                            code: INVALID_PARAMS,
                            message: "missing or invalid 'transfer_id' parameter".into(),
                            data: None,
                        })?;

                    // With a per-request GatewayManager we cannot look up
                    // transfers initiated by a previous request. Return a
                    // structured "not found" response rather than an RPC
                    // error so the caller can distinguish missing from broken.
                    //
                    // When GatewayManager is promoted to DaemonState this
                    // will return real transfer data.
                    Ok(serde_json::json!({
                        "transfer_id": transfer_id,
                        "status": "not_found",
                        "message": "transfer not found (gateway state is ephemeral in alpha)",
                    }))
                })
            }),
        );
    }

    // gateway.list -- list all transfers
    {
        handler.register(
            "gateway.list",
            Arc::new(move |_params| {
                Box::pin(async move {
                    // Ephemeral gateway -- no persistent transfers to list.
                    // Returns empty array. Will be populated once
                    // GatewayManager lives in DaemonState.
                    Ok(serde_json::json!({
                        "transfers": [],
                        "count": 0,
                        "message": "gateway state is ephemeral in alpha",
                    }))
                })
            }),
        );
    }

    // gateway.initiate_transfer -- Phase G.1 cross-network transfer.
    //
    // Alpha-default inert: when state.transfer_coordinator is None,
    // returns an explicit error so callers can distinguish "not wired"
    // from "in-flight failure". When wired, drives the full state
    // machine (Lock → ShardsHandedOff → Registered → Released, with
    // rollback on rejection / timeout) and returns a TransferReceipt.
    {
        let s = state.clone();
        handler.register(
            "gateway.initiate_transfer",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_initiate_transfer(&s, params).await })
            }),
        );
    }
}

/// Handler body for `gateway.initiate_transfer`. Extracted so it can be
/// covered by direct unit tests without going through `RequestHandler`.
async fn handle_initiate_transfer(
    state: &DaemonState,
    params: serde_json::Value,
) -> Result<serde_json::Value, RpcError> {
    use crate::gateway::{ShardManifestEntry, TransferCoordinator};
    use trustchain::proof_of_state::StateProof;

    let coord: Arc<TransferCoordinator> = match state.transfer_coordinator.as_ref() {
        Some(c) => c.clone(),
        None => {
            return Err(RpcError {
                code: INTERNAL_ERROR,
                message: "transfer coordinator not configured".into(),
                data: None,
            });
        }
    };

    let asset_id_str = params
        .get("asset_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| RpcError {
            code: INVALID_PARAMS,
            message: "missing 'asset_id' parameter".into(),
            data: None,
        })?;

    let target_chain_id = params
        .get("target_chain_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| RpcError {
            code: INVALID_PARAMS,
            message: "missing 'target_chain_id' parameter".into(),
            data: None,
        })?
        .to_string();

    let target_peer = params
        .get("target_peer")
        .and_then(|v| v.as_str())
        .ok_or_else(|| RpcError {
            code: INVALID_PARAMS,
            message: "missing 'target_peer' (cert fingerprint) parameter".into(),
            data: None,
        })?
        .to_string();

    let target_scope = match params
        .get("target_scope")
        .and_then(|v| v.as_str())
        .unwrap_or("network")
    {
        "device" | "Device" => hypermesh_lib::BlockchainScope::Device,
        _ => hypermesh_lib::BlockchainScope::Network,
    };

    // Optional shard manifest. Empty manifest is valid (asset has no
    // shards beyond its definition block).
    let manifest: Vec<ShardManifestEntry> = match params.get("shard_manifest") {
        Some(v) if v.is_array() => serde_json::from_value(v.clone()).map_err(|e| RpcError {
            code: INVALID_PARAMS,
            message: format!("invalid shard_manifest: {e}"),
            data: None,
        })?,
        _ => Vec::new(),
    };

    let state_proof = StateProof::generate_from_network(&state.node_id)
        .await
        .map_err(|e| RpcError {
            code: INTERNAL_ERROR,
            message: format!("state proof generation failed: {e}"),
            data: None,
        })?;

    let _ = coord; // ensure import is used even when callers haven't wired the coordinator.
    let asset_id = hypermesh_lib::AssetId::from(asset_id_str);
    match state
        .transfer_coordinator
        .as_ref()
        .expect("checked above")
        .initiate(
            asset_id,
            target_chain_id,
            target_peer,
            target_scope,
            manifest,
            state_proof,
        )
        .await
    {
        Ok(outcome) => Ok(serde_json::json!({
            "transfer_id": outcome.transfer_id,
            "source_block_hash": outcome.source_block_hash,
            "target_block_hash": outcome.target_block_hash,
            "completed_at": outcome.completed_at,
            "status": "completed",
        })),
        Err(e) => Err(RpcError {
            code: INTERNAL_ERROR,
            message: format!("transfer failed: {e}"),
            data: None,
        }),
    }
}

#[cfg(test)]
#[path = "tests/gateway.rs"]
mod tests;
