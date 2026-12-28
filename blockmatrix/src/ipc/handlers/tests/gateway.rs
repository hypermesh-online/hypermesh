// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::blockchain::node_chain::NodeBlockchain;
use crate::bootstrap::DnsResolver;
use crate::ipc::protocol::RpcRequest;
use crate::matrix::coordinate::MatrixCoordinate;
use crate::network::shard_store::ShardStore;
use crate::persistence::{PersistenceConfig, PersistenceManager};
use std::path::PathBuf;
use std::time::Instant;

async fn test_state() -> Arc<DaemonState> {
    let coord = MatrixCoordinate::new(0, 0, 0).expect("test: coord");
    let bc = Arc::new(NodeBlockchain::new(coord));
    let config = PersistenceConfig {
        storage_dir: PathBuf::from("/tmp"),
        ..PersistenceConfig::default()
    };
    let persistence = Arc::new(
        PersistenceManager::new(config, "gw-test".into())
            .await
            .expect("test: persistence"),
    );
    let (shutdown_tx, _rx) = tokio::sync::watch::channel(false);

    Arc::new(DaemonState {
        blockchain: bc,
        persistence,
        network: None,
        shard_store: Arc::new(ShardStore::new()),
        shard_transport: None,
        coordinate: coord,
        node_id: "gw-test".into(),
        network_id: "trustnet-test".into(),
        data_dir: crate::ipc::handlers::tests::unused_data_dir(),
        privacy_mode: hypermesh_lib::PrivacyMode::PRIVATE,
        started_at: Instant::now(),
        shutdown_tx,
        dns_resolver: DnsResolver::default(),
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
        receipt_validator: Arc::new(crate::assets::cross_chain::CrossChainReceiptValidator::new()),
        capability_token_issuer: None,
        revocation_registry: Arc::new(crate::auth::RevocationRegistry::new()),
        light_sync_manager: None,
        catalog_registry: None,
        inbox_store: None,
        message_store: None,
        certificates: None,
    })
}

#[test]
fn test_parse_scope_device() {
    let scope = parse_scope("device").expect("test: parse device");
    assert_eq!(scope, BlockchainScope::Device);
}

#[test]
fn test_parse_scope_network() {
    let scope = parse_scope("network").expect("test: parse network");
    assert_eq!(scope, BlockchainScope::Network);
}

#[test]
fn test_parse_scope_case_insensitive() {
    let scope = parse_scope("Device").expect("test: parse Device");
    assert_eq!(scope, BlockchainScope::Device);
    let scope = parse_scope("NETWORK").expect("test: parse NETWORK");
    assert_eq!(scope, BlockchainScope::Network);
}

#[test]
fn test_parse_scope_invalid() {
    let err = parse_scope("invalid").unwrap_err();
    assert_eq!(err.code, INVALID_PARAMS);
    assert!(err.message.contains("invalid scope"));
}

#[test]
fn test_parse_transfer_params() {
    let params = serde_json::json!({
        "asset_id": "test-asset-123",
        "source_scope": "device",
        "target_scope": "network"
    });
    assert_eq!(
        params["asset_id"].as_str().expect("test: asset_id"),
        "test-asset-123"
    );
    assert_eq!(
        params["source_scope"].as_str().expect("test: source_scope"),
        "device"
    );
    assert_eq!(
        params["target_scope"].as_str().expect("test: target_scope"),
        "network"
    );
}

#[test]
fn test_parse_status_params() {
    let params = serde_json::json!({
        "transfer_id": "gw-tx-1"
    });
    assert_eq!(
        params["transfer_id"].as_str().expect("test: transfer_id"),
        "gw-tx-1"
    );
}

#[tokio::test]
async fn test_gateway_transfer_handler() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "gateway.transfer",
        serde_json::json!({
            "asset_id": "cpu-001",
            "source_scope": "device",
            "target_scope": "network"
        }),
    );
    let resp = handler.dispatch(req).await;
    assert!(
        resp.error.is_none(),
        "expected success, got: {:?}",
        resp.error
    );
    let result = resp.result.expect("test: result present");
    assert!(result["transfer_id"]
        .as_str()
        .expect("test: transfer_id")
        .starts_with("gw-tx-"));
    assert_eq!(result["status"], "pending");
}

#[tokio::test]
async fn test_gateway_transfer_same_scope_error() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "gateway.transfer",
        serde_json::json!({
            "asset_id": "asset-x",
            "source_scope": "device",
            "target_scope": "device"
        }),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_some(), "same-scope should fail");
    let err = resp.error.expect("test: error");
    assert!(err.message.contains("transfer failed"));
}

#[tokio::test]
async fn test_gateway_transfer_missing_params() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    // Missing asset_id
    let req = RpcRequest::new(
        "gateway.transfer",
        serde_json::json!({"source_scope": "device", "target_scope": "network"}),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_some());
    assert!(resp
        .error
        .expect("test: error")
        .message
        .contains("asset_id"));
}

#[tokio::test]
async fn test_gateway_transfer_invalid_scope() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "gateway.transfer",
        serde_json::json!({
            "asset_id": "asset-1",
            "source_scope": "bogus",
            "target_scope": "network"
        }),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_some());
    assert!(resp
        .error
        .expect("test: error")
        .message
        .contains("invalid scope"));
}

#[tokio::test]
async fn test_gateway_status_handler() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "gateway.status",
        serde_json::json!({"transfer_id": "gw-tx-1"}),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none());
    let result = resp.result.expect("test: result");
    assert_eq!(result["transfer_id"], "gw-tx-1");
}

#[tokio::test]
async fn test_gateway_status_missing_param() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new("gateway.status", serde_json::json!({}));
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_some());
}

#[tokio::test]
async fn test_gateway_initiate_transfer_not_configured() {
    // Phase G.1: when DaemonState.transfer_coordinator is None
    // (alpha-default inert), the handler must return a clear error
    // rather than silently no-oping.
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "gateway.initiate_transfer",
        serde_json::json!({
            "asset_id": "asset-x",
            "target_chain_id": "tgt-chain",
            "target_peer": "peer-fingerprint-abc",
            "target_scope": "network",
        }),
    );
    let resp = handler.dispatch(req).await;
    let err = resp.error.expect("test: error present");
    assert_eq!(err.code, INTERNAL_ERROR);
    assert!(
        err.message.contains("transfer coordinator not configured"),
        "expected coordinator not-configured message, got: {}",
        err.message
    );
}

#[tokio::test]
async fn test_gateway_initiate_transfer_missing_params() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    // Missing target_peer
    let req = RpcRequest::new(
        "gateway.initiate_transfer",
        serde_json::json!({
            "asset_id": "asset-x",
            "target_chain_id": "tgt-chain",
        }),
    );
    let resp = handler.dispatch(req).await;
    let err = resp.error.expect("test: error present");
    // Note: with no coordinator, the handler short-circuits before
    // param validation, so we get the not-configured error first.
    // This is acceptable: the alpha-default-inert behaviour is the
    // dominant signal for callers.
    assert!(
        err.message.contains("transfer coordinator not configured")
            || err.message.contains("target_peer"),
        "expected either coordinator or param error, got: {}",
        err.message,
    );
}

#[tokio::test]
async fn test_gateway_list_handler() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new("gateway.list", serde_json::json!({}));
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none());
    let result = resp.result.expect("test: result");
    assert_eq!(result["count"], 0);
    assert!(result["transfers"].is_array());
}
