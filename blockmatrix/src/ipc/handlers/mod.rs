// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! IPC handler modules for daemon RPC methods.
//!
//! Each submodule registers a group of related methods. The [`register_all`]
//! function wires every handler into a [`RequestHandler`].

pub mod asset;
pub mod auth;
pub mod blockchain;
pub mod caesar;
pub mod capability_registry;
pub mod catalog;
pub mod catalog_types;
pub mod certificates;
pub mod config;
pub mod dashboard;
pub mod dns;
pub mod domain;
pub mod fetch;
pub mod gateway;
pub mod identity;
pub mod intelligence;
pub mod message;
pub mod network;
pub mod ngauge;
mod package;
mod put;
pub mod shard;
pub mod share;
pub mod stoq;
pub mod store;
pub mod system;
pub mod topology;
pub mod trustchain;
pub mod trustchain_x509;
pub mod write;

use std::sync::Arc;

use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::{RpcError, INVALID_PARAMS};
use crate::ipc::state::DaemonState;

/// What this node tells anybody. A gateway asks these, and passes the answers to the whole world.
pub const PUBLIC: [&str; 3] = ["node.public", "ngauge.public", "trustchain.public"];

/// Register all built-in IPC handlers (ping, shutdown, status, and domain
/// modules) against the provided [`RequestHandler`].
pub fn register_all(handler: &mut RequestHandler, state: Arc<DaemonState>) {
    // --- core: ping / shutdown / status ---
    handler.register(
        "ping",
        Arc::new(|_params| Box::pin(async { Ok(serde_json::json!("pong")) })),
    );

    {
        let s = state.clone();
        handler.register(
            "shutdown",
            Arc::new(move |_params| {
                let s = s.clone();
                Box::pin(async move {
                    let _ = s.shutdown_tx.send(true);
                    Ok(serde_json::json!({"status": "shutting_down"}))
                })
            }),
        );
    }

    {
        let s = state.clone();
        handler.register(
            "status",
            Arc::new(move |_params| {
                let s = s.clone();
                Box::pin(async move {
                    let height = s.blockchain.get_height().await;
                    let peer_count = match &s.network {
                        Some(net) => net.get_connected_nodes().await.len(),
                        None => 0,
                    };
                    let unlisted = s.network.as_ref().map(|net| net.unlisted());
                    let uptime = s.started_at.elapsed().as_secs();
                    let (used, limit) = s.shard_store.lent();
                    Ok(serde_json::json!({
                        "node_id": s.node_id,
                        "network_id": s.network_id,
                        "coordinate": {
                            "x": s.coordinate.x,
                            "y": s.coordinate.y,
                            "z": s.coordinate.z,
                        },
                        "chain_height": height,
                        "privacy_mode": s.privacy_mode,
                        "peers": peer_count,
                        "not_listed_by": unlisted.unwrap_or_default(),
                        "lending": { "used_bytes": used, "limit_bytes": limit },
                        "uptime_secs": uptime,
                    }))
                })
            }),
        );
    }

    {
        let network = serde_json::json!({
            "node_id": state.node_id,
            "network_id": state.network_id,
        });
        handler.register(
            "node.public",
            Arc::new(move |_params| {
                let network = network.clone();
                Box::pin(async move { Ok(network) })
            }),
        );
    }

    // --- domain modules ---
    dns::register(handler, &state);
    domain::register(handler, &state);
    blockchain::register(handler, &state);
    network::register(handler, &state);
    identity::register(handler, &state);
    topology::register(handler, &state);
    asset::register(handler, &state);
    dashboard::register(handler, &state);
    shard::register(handler, &state);
    store::register(handler, &state);
    fetch::register(handler, &state);
    write::register(handler, &state);
    gateway::register(handler, &state);
    share::register(handler, &state);
    message::register(handler, &state);
    intelligence::register(handler, &state);
    caesar::register(handler, &state);
    ngauge::register(handler, &state);
    trustchain::register(handler, &state);
    certificates::register(handler, &state);
    stoq::register(handler, &state);
    system::register(handler, &state);
    auth::register(handler, &state);
    catalog::register(handler, &state);
    catalog_types::register(handler, &state);
    package::register(handler, &state);
    config::register(handler);

    // Phase K.2 — install capability enforcement when the daemon was
    // started with an issuer. Alpha-default inert: when no issuer is
    // configured, the handler dispatches with no token check (preserves
    // pre-K.2 localhost-only IPC behavior).
    if let Some(issuer) = state.capability_token_issuer.as_ref() {
        let ctx = crate::ipc::handler::CapabilityContext::new(
            issuer.as_ref(),
            state.revocation_registry.clone(),
        );
        handler.set_capability_context(ctx);
    }
}

/// The node that `name` gives. What is meant for a mistyped one would wait for nobody.
fn a_node<'a>(params: &'a serde_json::Value, name: &str) -> Result<&'a str, RpcError> {
    let given = params[name].as_str().unwrap_or_default();
    let mut id = [0u8; 32];
    if hex::decode_to_slice(given, &mut id).is_ok() && given == hex::encode(id) {
        return Ok(given);
    }
    Err(RpcError {
        code: INVALID_PARAMS,
        message: format!(
            "'{name}' must be a node id, 64 characters as `hypermesh peer list` shows them, \
             not '{given}'"
        ),
        data: None,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::blockchain::node_chain::NodeBlockchain;
    use crate::ipc::protocol::RpcRequest;
    use crate::matrix::coordinate::MatrixCoordinate;
    use crate::network::shard_store::ShardStore;
    use crate::persistence::{PersistenceConfig, PersistenceManager};
    use std::path::PathBuf;
    use std::time::Instant;

    /// A data directory that does not exist and that no other test uses.
    pub(crate) fn unused_data_dir() -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let nth = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        std::env::temp_dir().join(format!("hm-unused-{}-{nth}", std::process::id()))
    }

    /// A node id has the form of a key hash.
    pub(crate) const TEST_NODE_ID: &str =
        "7e577e577e577e577e577e577e577e577e577e577e577e577e577e577e577e57";

    /// A minimal DaemonState for a test that writes nothing to disk.
    pub(crate) async fn test_state() -> Arc<DaemonState> {
        test_state_in(unused_data_dir()).await
    }

    /// The same, for a test that does.
    pub(crate) async fn test_state_in(data_dir: PathBuf) -> Arc<DaemonState> {
        let coord = MatrixCoordinate::new(0, 0, 0).expect("test: valid coord");
        let blockchain = Arc::new(NodeBlockchain::new(coord));
        let config = PersistenceConfig {
            storage_dir: PathBuf::from("/tmp"),
            ..PersistenceConfig::default()
        };
        let persistence = Arc::new(
            PersistenceManager::new(config, "test-node".to_string())
                .await
                .expect("test: create persistence"),
        );
        let (shutdown_tx, _rx) = tokio::sync::watch::channel(false);
        let dns = crate::bootstrap::DnsResolver::default();

        Arc::new(DaemonState {
            blockchain,
            persistence,
            network: None,
            shard_store: Arc::new(ShardStore::new()),
            shard_transport: None,
            coordinate: coord,
            node_id: TEST_NODE_ID.to_string(),
            network_id: "mesh".to_string(),
            data_dir,
            privacy_mode: hypermesh_lib::PrivacyMode::PRIVATE,
            started_at: Instant::now(),
            shutdown_tx,
            dns_resolver: dns,
            shard_location_index: None,
            consumer_provider_manager: None,
            payments: None,
            #[cfg(feature = "intelligence")]
            ngauge_bridge: None,
            #[cfg(feature = "intelligence")]
            federation_manager: None,
            #[cfg(feature = "intelligence")]
            threshold_coordinator: None,
            transfer_coordinator: None,
            foundation_signing_key: None,
            dns_registrar: None,
            release_feed_subscriber: None,
            receipt_validator: Arc::new(
                crate::assets::cross_chain::CrossChainReceiptValidator::new(),
            ),
            capability_token_issuer: None,
            revocation_registry: Arc::new(crate::auth::RevocationRegistry::new()),
            light_sync_manager: None,
            catalog_registry: None,
            inbox_store: None,
            message_store: None,
            certificates: None,
        })
    }

    #[tokio::test]
    async fn test_register_all_ping() {
        let state = test_state().await;
        let mut handler = RequestHandler::new();
        register_all(&mut handler, state);

        let req = RpcRequest::new("ping", serde_json::json!(null));
        let resp = handler.dispatch(req).await;
        assert!(resp.error.is_none());
        assert_eq!(
            resp.result.expect("test: result present"),
            serde_json::json!("pong"),
        );
    }

    #[tokio::test]
    async fn test_register_all_status() {
        let state = test_state().await;
        let mut handler = RequestHandler::new();
        register_all(&mut handler, state);

        let req = RpcRequest::new("status", serde_json::json!(null));
        let resp = handler.dispatch(req).await;
        assert!(resp.error.is_none());
        let result = resp.result.expect("test: result present");
        assert_eq!(result["node_id"], TEST_NODE_ID);
    }

    #[tokio::test]
    async fn test_register_all_has_domain_methods() {
        let state = test_state().await;
        let mut handler = RequestHandler::new();
        register_all(&mut handler, state);

        // Verify domain handlers are registered by calling them
        for method in &[
            "dns.resolve",
            "dns.list",
            "domain.register",
            "domain.list",
            "domain.join",
            "blockchain.height",
            "blockchain.block",
            "blockchain.validate",
            "network.peers",
            "network.connect",
            "network.disconnect",
            "topology.info",
            "topology.neighbors",
            "topology.routing_cost",
            "topology.path",
            "asset.list",
            "asset.write",
            "asset.read",
            "store",
            "fetch",
            "dashboard.deploy",
            "dashboard.list",
            "dashboard.info",
            "gateway.transfer",
            "gateway.status",
            "gateway.list",
            "gateway.initiate_transfer",
            "share.send",
            "share.revoke",
            "share.list",
            "share.inbox",
            "share.accept",
            "share.reject",
            "message.send",
            "message.inbox",
            "message.history",
            "message.read",
            "identity.pubkey",
            "peer.pubkey",
            "intelligence.stats",
            "caesar.overview",
            "caesar.request",
            "caesar.pay",
            "caesar.cancel",
            "caesar.list",
            "caesar.show",
            "caesar.prices",
            "ngauge.capacity",
            "ngauge.traffic",
            "ngauge.public",
            "trustchain.status",
            "trustchain.certs",
            "trustchain.identity",
            "trustchain.federation",
            "trustchain.issue",
            "trustchain.validate",
            "trustchain.revoke",
            "trustchain.log",
            "trustchain.public",
            "stoq.stats",
            "stoq.connections",
            "config.show",
            "config.get",
            "auth.create_session",
            "auth.list_sessions",
            "auth.revoke_session",
            "catalog.dependencies",
            "catalog.search",
            "catalog.publish",
            "catalog.get",
            "package.publish",
            "package.resolve",
            "package.list",
            "package.info",
        ] {
            let req = RpcRequest::new(method, serde_json::json!({}));
            let resp = handler.dispatch(req).await;
            // Should NOT be "method not found" -- handler exists
            if let Some(ref err) = resp.error {
                assert_ne!(
                    err.code,
                    crate::ipc::protocol::METHOD_NOT_FOUND,
                    "method {method} should be registered",
                );
            }
        }
    }
}
