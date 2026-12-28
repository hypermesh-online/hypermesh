// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::catalog::provider::test_support::{FakeCatalogProvider, FakeTypedef};
use crate::catalog::{CatalogProvider, CatalogTypeInfo};
use crate::ipc::protocol::RpcRequest;

fn hash_from(label: &[u8]) -> ContentHash {
    ContentHash::from_bytes(*blake3::hash(label).as_bytes())
}

fn typedef(name: &str, hash: ContentHash, deps: Vec<ContentHash>) -> FakeTypedef {
    FakeTypedef {
        info: CatalogTypeInfo {
            type_name: name.to_string(),
            type_hash: hash,
            version: "1.0.0".to_string(),
        },
        dependencies: deps,
    }
}

/// Build a [`DaemonState`] with a fake catalog provider already
/// wired in. We mutate the `catalog_registry` field after building
/// via the shared `tests::test_state()` helper so we exercise the
/// real "Some(provider)" branch.
async fn state_with_provider(provider: Arc<dyn CatalogProvider>) -> Arc<DaemonState> {
    let base = super::super::tests::test_state().await;
    // Re-build with the provider field populated. We cannot mutate
    // through `Arc<DaemonState>`, so reconstruct.
    let coord = base.coordinate;
    let blockchain = base.blockchain.clone();
    let persistence = base.persistence.clone();
    let (shutdown_tx, _rx) = tokio::sync::watch::channel(false);
    Arc::new(DaemonState {
        blockchain,
        persistence,
        network: None,
        shard_store: base.shard_store.clone(),
        shard_transport: None,
        coordinate: coord,
        node_id: base.node_id.clone(),
        network_id: base.network_id.clone(),
        data_dir: base.data_dir.clone(),
        privacy_mode: base.privacy_mode,
        started_at: base.started_at,
        shutdown_tx,
        dns_resolver: base.dns_resolver.clone(),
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
        catalog_registry: Some(provider),
        inbox_store: None,
        message_store: None,
        certificates: None,
    })
}

#[tokio::test]
async fn test_catalog_dependencies_no_registry_returns_alpha() {
    // test_state() leaves catalog_registry = None.
    let state = super::super::tests::test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "catalog.dependencies",
        serde_json::json!({"type_name": "Message"}),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none(), "unexpected error: {:?}", resp.error);
    let result = resp.result.expect("test: result present");
    assert_eq!(result["status"], "alpha");
    assert!(
        result["note"]
            .as_str()
            .expect("test: note str")
            .contains("not wired"),
        "note should explain that registry is not wired: {:?}",
        result["note"]
    );
    assert_eq!(result["total"], 0);
    assert!(result["direct_deps"].as_array().expect("array").is_empty());
    assert!(result["transitive_deps"]
        .as_array()
        .expect("array")
        .is_empty());
    assert!(result["missing"].as_array().expect("array").is_empty());
}

#[tokio::test]
async fn test_catalog_dependencies_unknown_type_name() {
    let provider = Arc::new(FakeCatalogProvider::new());
    let state = state_with_provider(provider).await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "catalog.dependencies",
        serde_json::json!({"type_name": "Nonexistent"}),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none(), "unexpected error: {:?}", resp.error);
    let result = resp.result.expect("test: result present");
    assert_eq!(result["status"], "ok");
    assert!(result["note"]
        .as_str()
        .expect("test: note str")
        .contains("type not found"));
    assert_eq!(result["total"], 0);
}

#[tokio::test]
async fn test_catalog_dependencies_real_graph_by_hash() {
    // Build A -> B -> C and query A by content hash. Expect direct=[B],
    // transitive=[C], missing=[], total=2.
    let provider = Arc::new(FakeCatalogProvider::new());
    let c_hash = hash_from(b"C-leaf");
    let b_hash = hash_from(b"B-mid");
    let a_hash = hash_from(b"A-root");
    provider.insert(typedef("C", c_hash, vec![])).await;
    provider.insert(typedef("B", b_hash, vec![c_hash])).await;
    provider.insert(typedef("A", a_hash, vec![b_hash])).await;

    let state = state_with_provider(provider).await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "catalog.dependencies",
        serde_json::json!({"type_hash": hex::encode(a_hash.as_bytes())}),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none(), "unexpected error: {:?}", resp.error);
    let result = resp.result.expect("test: result present");

    assert_eq!(result["status"], "ok");
    assert_eq!(
        result["type_hash"].as_str().expect("hex"),
        hex::encode(a_hash.as_bytes())
    );
    assert_eq!(result["total"], 2);

    let direct = result["direct_deps"].as_array().expect("direct array");
    assert_eq!(direct.len(), 1, "exactly one direct dep");
    assert_eq!(direct[0]["name"], "B");
    assert_eq!(direct[0]["depth"], 1);
    assert_eq!(
        direct[0]["type_hash"].as_str().expect("hash"),
        hex::encode(b_hash.as_bytes())
    );

    let trans = result["transitive_deps"]
        .as_array()
        .expect("transitive array");
    assert_eq!(trans.len(), 1, "exactly one transitive dep");
    assert_eq!(trans[0]["name"], "C");
    assert_eq!(trans[0]["depth"], 2);

    let missing = result["missing"].as_array().expect("missing array");
    assert!(missing.is_empty());
}

#[tokio::test]
async fn test_catalog_dependencies_real_graph_by_name() {
    let provider = Arc::new(FakeCatalogProvider::new());
    let b_hash = hash_from(b"name-b");
    let a_hash = hash_from(b"name-a");
    provider.insert(typedef("B", b_hash, vec![])).await;
    provider.insert(typedef("A", a_hash, vec![b_hash])).await;

    let state = state_with_provider(provider).await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "catalog.dependencies",
        serde_json::json!({"type_name": "A"}),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none(), "unexpected error: {:?}", resp.error);
    let result = resp.result.expect("test: result present");

    assert_eq!(result["status"], "ok");
    assert_eq!(result["total"], 1);
    assert_eq!(
        result["type_hash"].as_str().expect("hash"),
        hex::encode(a_hash.as_bytes())
    );
    let direct = result["direct_deps"].as_array().expect("direct array");
    assert_eq!(direct.len(), 1);
    assert_eq!(direct[0]["name"], "B");
}

#[tokio::test]
async fn test_catalog_dependencies_missing_surfaces_honestly() {
    // A declares a dep on a phantom hash that has no typedef.
    let provider = Arc::new(FakeCatalogProvider::new());
    let phantom = hash_from(b"phantom-dep");
    let a_hash = hash_from(b"A-missing-dep");
    provider.insert(typedef("A", a_hash, vec![phantom])).await;

    let state = state_with_provider(provider).await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "catalog.dependencies",
        serde_json::json!({"type_hash": hex::encode(a_hash.as_bytes())}),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none(), "unexpected error: {:?}", resp.error);
    let result = resp.result.expect("test: result present");

    assert_eq!(result["status"], "ok");
    assert_eq!(result["total"], 0, "phantom counted only as missing");
    let missing = result["missing"].as_array().expect("missing array");
    assert_eq!(missing.len(), 1);
    assert_eq!(
        missing[0].as_str().expect("hex"),
        hex::encode(phantom.as_bytes())
    );
}

#[tokio::test]
async fn test_catalog_dependencies_invalid_params() {
    // Wire a real provider so the handler reaches param parsing.
    let provider = Arc::new(FakeCatalogProvider::new());
    let state = state_with_provider(provider).await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new("catalog.dependencies", serde_json::json!({}));
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_some(), "expected INVALID_PARAMS error");
    let err = resp.error.expect("test: error present");
    assert_eq!(err.code, INVALID_PARAMS);
    assert!(
        err.message.contains("type_hash") && err.message.contains("type_name"),
        "error must mention both alternatives: {}",
        err.message,
    );
}

#[tokio::test]
async fn test_catalog_dependencies_invalid_hex_length() {
    let provider = Arc::new(FakeCatalogProvider::new());
    let state = state_with_provider(provider).await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "catalog.dependencies",
        serde_json::json!({"type_hash": "deadbeef"}),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_some());
    let err = resp.error.expect("test: error present");
    assert_eq!(err.code, INVALID_PARAMS);
    assert!(err.message.contains("64 hex chars"));
}

#[tokio::test]
async fn test_catalog_dependencies_invalid_hex_chars() {
    let provider = Arc::new(FakeCatalogProvider::new());
    let state = state_with_provider(provider).await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    // 64 chars but contains non-hex.
    let bad = "z".repeat(64);
    let req = RpcRequest::new(
        "catalog.dependencies",
        serde_json::json!({ "type_hash": bad }),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_some());
    let err = resp.error.expect("test: error present");
    assert_eq!(err.code, INVALID_PARAMS);
    assert!(err.message.contains("invalid hex"));
}

// =====================================================================
// catalog.search — M.4.5c.2
// =====================================================================

#[tokio::test]
async fn test_catalog_search_no_registry_returns_alpha() {
    let state = super::super::tests::test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new("catalog.search", serde_json::json!({"query": "Message"}));
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none(), "unexpected error: {:?}", resp.error);
    let result = resp.result.expect("test: result");
    assert_eq!(result["status"], "alpha");
    assert!(result["note"]
        .as_str()
        .expect("test: note str")
        .contains("not wired"));
    assert_eq!(result["query"], "Message");
    assert_eq!(result["total"], 0);
    assert!(result["matches"]
        .as_array()
        .expect("matches array")
        .is_empty());
    assert_eq!(result["neighbors_queried"], 0);
}

#[tokio::test]
async fn test_catalog_search_local_only_no_recursive() {
    // FakeCatalogProvider with three typedefs; query "Inv" matches
    // exactly one and the response carries source="local".
    let provider = Arc::new(FakeCatalogProvider::new());
    let msg_h = hash_from(b"msg-typedef");
    let inv_h = hash_from(b"inv-typedef");
    let doc_h = hash_from(b"doc-typedef");
    provider.insert(typedef("Message", msg_h, vec![])).await;
    provider.insert(typedef("Invitation", inv_h, vec![])).await;
    provider.insert(typedef("Document", doc_h, vec![])).await;

    let state = state_with_provider(provider).await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "catalog.search",
        serde_json::json!({"query": "Inv", "recursive": false}),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none(), "unexpected error: {:?}", resp.error);
    let result = resp.result.expect("test: result");
    assert_eq!(result["status"], "ok");
    assert_eq!(result["query"], "Inv");
    assert_eq!(result["neighbors_queried"], 0);

    let matches = result["matches"].as_array().expect("matches array");
    assert_eq!(matches.len(), 1, "exactly one local match");
    assert_eq!(matches[0]["name"], "Invitation");
    assert_eq!(matches[0]["source"], "local");
    assert_eq!(
        matches[0]["type_hash"].as_str().expect("hash"),
        hex::encode(inv_h.as_bytes()),
    );
}

#[tokio::test]
async fn test_catalog_search_local_browse_all_empty_query() {
    let provider = Arc::new(FakeCatalogProvider::new());
    let a_h = hash_from(b"AAA");
    let b_h = hash_from(b"BBB");
    provider.insert(typedef("Alpha", a_h, vec![])).await;
    provider.insert(typedef("Beta", b_h, vec![])).await;

    let state = state_with_provider(provider).await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new("catalog.search", serde_json::json!({"query": ""}));
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none(), "unexpected error: {:?}", resp.error);
    let result = resp.result.expect("test: result");
    assert_eq!(result["status"], "ok");
    let matches = result["matches"].as_array().expect("matches array");
    assert_eq!(matches.len(), 2, "empty query browses all");
    for m in matches {
        assert_eq!(m["source"], "local");
    }
}

#[tokio::test]
async fn test_catalog_search_recursive_no_network() {
    // recursive=true but state.network is None: handler returns
    // local-only matches with an honest note explaining the situation.
    let provider = Arc::new(FakeCatalogProvider::new());
    let m_h = hash_from(b"msg-recursive");
    provider.insert(typedef("Message", m_h, vec![])).await;
    let state = state_with_provider(provider).await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "catalog.search",
        serde_json::json!({"query": "Message", "recursive": true, "max_neighbors": 4}),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none(), "unexpected error: {:?}", resp.error);
    let result = resp.result.expect("test: result");
    assert_eq!(result["status"], "ok");
    assert!(
        result["note"]
            .as_str()
            .expect("test: note str")
            .contains("no network manager"),
        "must explain that peer fan-out was skipped: {:?}",
        result["note"]
    );
    assert_eq!(result["neighbors_queried"], 0);
    let matches = result["matches"].as_array().expect("matches array");
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0]["name"], "Message");
    assert_eq!(matches[0]["source"], "local");
}

#[tokio::test]
async fn test_catalog_search_invalid_params_missing_query() {
    let provider = Arc::new(FakeCatalogProvider::new());
    let state = state_with_provider(provider).await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new("catalog.search", serde_json::json!({}));
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_some(), "missing query must error");
    let err = resp.error.expect("test: error present");
    assert_eq!(err.code, INVALID_PARAMS);
    assert!(
        err.message.contains("'query'"),
        "error must mention 'query': {}",
        err.message
    );
}

#[tokio::test]
async fn test_catalog_search_no_match_returns_empty_array() {
    let provider = Arc::new(FakeCatalogProvider::new());
    let h = hash_from(b"only-one");
    provider.insert(typedef("OnlyOne", h, vec![])).await;
    let state = state_with_provider(provider).await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "catalog.search",
        serde_json::json!({"query": "Nonexistent"}),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none());
    let result = resp.result.expect("test: result");
    assert_eq!(result["status"], "ok");
    assert_eq!(result["total"], 0);
    assert!(result["matches"]
        .as_array()
        .expect("matches array")
        .is_empty());
}
