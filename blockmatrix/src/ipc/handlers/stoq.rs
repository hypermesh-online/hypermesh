// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! STOQ transport IPC handlers: stats, connections.
//!
//! Exposes STOQ transport state through the daemon IPC. Connection data comes
//! from [`DaemonState::network`] which wraps the STOQ transport layer.

use std::sync::Arc;

use crate::ipc::handler::RequestHandler;
use crate::ipc::state::DaemonState;
use crate::network::NetworkNode;

/// Register STOQ-related IPC methods.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    // stoq.stats -- connection count, transport status
    {
        let s = state.clone();
        handler.register(
            "stoq.stats",
            Arc::new(move |_params| {
                let s = s.clone();
                Box::pin(async move { handle_stats(&s).await })
            }),
        );
    }

    // stoq.connections -- list active QUIC connections
    {
        let s = state.clone();
        handler.register(
            "stoq.connections",
            Arc::new(move |_params| {
                let s = s.clone();
                Box::pin(async move { handle_connections(&s).await })
            }),
        );
    }
}

/// The peers this node is connected to.
pub(super) async fn peers(state: &DaemonState) -> Vec<NetworkNode> {
    match &state.network {
        Some(network) => network.get_connected_nodes().await,
        None => Vec::new(),
    }
}

/// What QUIC has counted and measured on the connection to a peer.
pub(super) fn link(peer: &NetworkNode) -> Option<serde_json::Value> {
    let connection = peer.connection.as_ref()?;
    let traffic = connection.traffic();
    Some(serde_json::json!({
        "node_id": peer.node_id,
        "address": peer.address.to_string(),
        "round_trip_ms": connection.rtt().as_secs_f64() * 1000.0,
        "sent_bytes": traffic.sent_bytes,
        "received_bytes": traffic.received_bytes,
        "lost_packets": traffic.lost_packets,
    }))
}

/// Transport stats: how many connections, and the bytes over those that are open now.
async fn handle_stats(
    state: &DaemonState,
) -> Result<serde_json::Value, crate::ipc::protocol::RpcError> {
    let peers = peers(state).await;
    let links = peers.iter().filter_map(|peer| peer.connection.as_ref());
    let traffic: Vec<_> = links.map(|connection| connection.traffic()).collect();
    Ok(serde_json::json!({
        "node_id": state.node_id,
        "connections": peers.len(),
        "transport_active": state.shard_transport.is_some(),
        "bytes_sent": traffic.iter().map(|one| one.sent_bytes).sum::<u64>(),
        "bytes_received": traffic.iter().map(|one| one.received_bytes).sum::<u64>(),
        "protocol": "QUIC",
        "privacy_mode": state.privacy_mode,
        "uptime_secs": state.started_at.elapsed().as_secs(),
    }))
}

/// Active QUIC connections, with what was measured on them.
async fn handle_connections(
    state: &DaemonState,
) -> Result<serde_json::Value, crate::ipc::protocol::RpcError> {
    let connections: Vec<_> = peers(state).await.iter().filter_map(link).collect();
    Ok(serde_json::json!({
        "count": connections.len(),
        "connections": connections,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::protocol::RpcRequest;

    #[tokio::test]
    async fn test_stoq_stats_returns_json() {
        let state = super::super::tests::test_state().await;
        let mut handler = RequestHandler::new();
        register(&mut handler, &state);

        let req = RpcRequest::new("stoq.stats", serde_json::json!({}));
        let resp = handler.dispatch(req).await;
        assert!(resp.error.is_none(), "unexpected error: {:?}", resp.error);
        let result = resp.result.expect("test: result present");

        assert_eq!(result["connections"], 0);
        assert_eq!(result["protocol"], "QUIC");
        assert_eq!(result["transport_active"], false);
        assert!(result["uptime_secs"].is_number());
    }

    #[tokio::test]
    async fn test_stoq_connections_returns_json() {
        let state = super::super::tests::test_state().await;
        let mut handler = RequestHandler::new();
        register(&mut handler, &state);

        let req = RpcRequest::new("stoq.connections", serde_json::json!({}));
        let resp = handler.dispatch(req).await;
        assert!(resp.error.is_none(), "unexpected error: {:?}", resp.error);
        let result = resp.result.expect("test: result present");

        assert_eq!(result["count"], 0);
        assert!(result["connections"].is_array());
    }
}
