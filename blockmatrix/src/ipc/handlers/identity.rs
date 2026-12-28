// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! `identity.pubkey` and `peer.pubkey`: the public keys of this node and of
//! the peers that proved theirs.

use std::sync::Arc;

use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use crate::ipc::state::DaemonState;

/// Register the methods that show public keys.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    let s = state.clone();
    handler.register(
        "identity.pubkey",
        Arc::new(move |_params| {
            let s = s.clone();
            Box::pin(async move { handle_identity_pubkey(&s) })
        }),
    );
    let s = state.clone();
    handler.register(
        "peer.pubkey",
        Arc::new(move |params| {
            let s = s.clone();
            Box::pin(async move { handle_peer_pubkey(params, &s).await })
        }),
    );
}

/// Return this node's FALCON-1024 and Kyber-1024 public keys.
///
/// Loads keys from the identity files in `data_dir`. If the identity
/// directory does not contain key files, returns an error.
fn handle_identity_pubkey(state: &DaemonState) -> Result<serde_json::Value, RpcError> {
    let identity_dir = crate::bootstrap::identity_dir(&state.data_dir);
    let falcon_pk_path = identity_dir.join("falcon_pubkey.der");
    let kyber_pk_path = identity_dir.join("kyber_pubkey.der");

    let falcon_pk = std::fs::read(&falcon_pk_path).map_err(|e| RpcError {
        code: INTERNAL_ERROR,
        message: format!(
            "failed to read FALCON public key from {}: {e}",
            falcon_pk_path.display()
        ),
        data: None,
    })?;

    let kyber_pk = std::fs::read(&kyber_pk_path).map_err(|e| RpcError {
        code: INTERNAL_ERROR,
        message: format!(
            "failed to read Kyber public key from {}: {e}",
            kyber_pk_path.display()
        ),
        data: None,
    })?;

    Ok(serde_json::json!({
        "node_id": state.node_id,
        "falcon_pubkey": hex::encode(&falcon_pk),
        "falcon_pubkey_bytes": falcon_pk.len(),
        "kyber_pubkey": hex::encode(&kyber_pk),
        "kyber_pubkey_bytes": kyber_pk.len(),
    }))
}

/// Look up a connected peer's FALCON public key by node_id or DNS name.
///
/// Params:
///   - `node_id` (string): Direct node ID lookup
///   - `name` (string): DNS name to resolve, then look up node ID
///
/// At least one of `node_id` or `name` must be provided. The FALCON
/// pubkey comes from the authenticated peers map (populated during
/// bilateral PoS handshake).
async fn handle_peer_pubkey(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    // Resolve node_id: either directly provided or via DNS name lookup
    let target_node_id = if let Some(nid) = params.get("node_id").and_then(|v| v.as_str()) {
        nid.to_string()
    } else if let Some(name) = params.get("name").and_then(|v| v.as_str()) {
        // Resolve DNS name to find the node
        match state.dns_resolver.resolve(name).await {
            Some(_addr) => {
                // DNS resolves to an address, but we need the node_id.
                // For alpha, attempt to find a peer whose node_id starts
                // with the name or check authenticated peers.
                return Err(RpcError {
                    code: INVALID_PARAMS,
                    message: format!(
                        "DNS name '{}' resolved but node_id lookup by name \
                         is not yet implemented -- use node_id directly",
                        name
                    ),
                    data: None,
                });
            }
            None => {
                return Err(RpcError {
                    code: INVALID_PARAMS,
                    message: format!("DNS name '{}' not found", name),
                    data: None,
                });
            }
        }
    } else {
        return Err(RpcError {
            code: INVALID_PARAMS,
            message: "provide either 'node_id' or 'name' parameter".into(),
            data: None,
        });
    };

    // Look up in authenticated peers
    let net = state.network.as_ref().ok_or_else(|| RpcError {
        code: INTERNAL_ERROR,
        message: "no network manager (private mode)".into(),
        data: None,
    })?;

    let auth_peers = net.authenticated_peers();
    let peers_map = auth_peers.read().await;

    match peers_map.get(&target_node_id) {
        Some(peer) => Ok(serde_json::json!({
            "node_id": peer.node_id,
            "falcon_pubkey": hex::encode(&peer.pubkey),
            "falcon_pubkey_bytes": peer.pubkey.len(),
            "coordinate": {
                "x": peer.coordinate.0,
                "y": peer.coordinate.1,
                "z": peer.coordinate.2,
            },
            "network_id": peer.network_id,
        })),
        None => {
            let short = &target_node_id[..8.min(target_node_id.len())];
            Err(RpcError {
                code: INVALID_PARAMS,
                message: format!("peer '{}...' not found in authenticated peers", short),
                data: None,
            })
        }
    }
}

#[cfg(test)]
#[path = "tests/identity.rs"]
mod tests;
