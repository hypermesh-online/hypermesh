// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! `network.peers`, `network.connect` and `network.disconnect`.

use hypermesh_lib::Why;
use std::net::SocketAddr;
use std::sync::Arc;

use super::put::{internal, invalid};
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::RpcError;
use crate::ipc::state::DaemonState;
use crate::network::NetworkManager;

/// Register network-related IPC methods.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    let s = state.clone();
    handler.register(
        "network.peers",
        Arc::new(move |_params| {
            let s = s.clone();
            Box::pin(async move { Ok(peers(&s).await) })
        }),
    );
    let s = state.clone();
    handler.register(
        "network.connect",
        Arc::new(move |params| {
            let s = s.clone();
            Box::pin(async move { connect(params, &s).await })
        }),
    );
    let s = state.clone();
    handler.register(
        "network.disconnect",
        Arc::new(move |params| {
            let s = s.clone();
            Box::pin(async move { disconnect(params, &s).await })
        }),
    );
}

/// The connected peers, those this node calls in vain, and those it was told to stay
/// disconnected from.
async fn peers(state: &DaemonState) -> serde_json::Value {
    let Some(network) = &state.network else {
        return serde_json::json!({
            "count": 0,
            "peers": [],
            "calling": [],
            "dropped": [],
            "note": "this node is running without a network",
        });
    };
    let nodes = network.get_connected_nodes().await;
    let peers: Vec<_> = nodes
        .iter()
        .map(|n| {
            serde_json::json!({
                "node_id": n.node_id,
                "address": n.address.to_string(),
                "coordinate": n.coordinate,
            })
        })
        .collect();
    let calling = network.calling().await.into_iter();
    let calling = calling.map(|(address, node_id)| {
        serde_json::json!({ "address": address.to_string(), "node_id": node_id })
    });
    serde_json::json!({
        "count": peers.len(),
        "peers": peers,
        "calling": calling.collect::<Vec<_>>(),
        "dropped": network.dropped_peers(),
    })
}

/// Connect to a peer and keep the link. This ends an earlier disconnect.
///
/// Params:
///   - `address` (string, required): `[ipv6]:port`
///   - `node_id` (string, optional): the only node to accept there
async fn connect(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let network = network_of(state)?;
    let address = address_of(&params)?;
    let peer = network.link(address, params["node_id"].as_str()).await;
    let peer = peer.map_err(|e| {
        let why = Why::of(&e).unwrap_or(Why::Refused);
        why.says(format!("not connected to {address}: {e:#}"))
    })?;
    Ok(serde_json::json!({ "node_id": peer, "address": address.to_string() }))
}

/// Disconnect from a peer. It is neither dialled nor let in, also after a
/// restart, until `network.connect` asks for it again.
///
/// Params:
///   - `node_id` (string, required)
async fn disconnect(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let network = network_of(state)?;
    if params["node_id"].is_null() && !params["address"].is_null() {
        let address = address_of(&params)?;
        let (node_id, was_connected) = network.unlink_at(address).await.map_err(internal)?;
        return Ok(serde_json::json!({
            "node_id": node_id,
            "address": address.to_string(),
            "was_connected": was_connected,
        }));
    }
    let node_id = params["node_id"].as_str().unwrap_or_default();
    let mut key_hash = [0u8; 32];
    hex::decode_to_slice(node_id, &mut key_hash)
        .map_err(|_| invalid("'node_id' must be the 64 hex digits of a node id"))?;
    // Node ids are written in lower case wherever they are compared.
    let node_id = hex::encode(key_hash);
    let was_connected = network.unlink(&node_id).await.map_err(internal)?;
    Ok(serde_json::json!({ "node_id": node_id, "was_connected": was_connected }))
}

fn address_of(params: &serde_json::Value) -> Result<SocketAddr, RpcError> {
    let address = params["address"].as_str();
    address
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| invalid("'address' must be an address and port, such as [fd00::1]:9292"))
}

fn network_of(state: &DaemonState) -> Result<&Arc<NetworkManager>, RpcError> {
    let network = state.network.as_ref();
    network.ok_or_else(|| internal("this node is running without a network"))
}

#[cfg(test)]
#[path = "tests/network.rs"]
mod tests;
