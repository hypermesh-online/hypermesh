use super::*;
use crate::ipc::handlers::tests::{test_state, test_state_in};
use crate::ipc::protocol::RpcRequest;

#[tokio::test]
async fn test_identity_pubkey_no_keys() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new("identity.pubkey", serde_json::json!({}));
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_some());
    let err = resp.error.expect("test: error");
    assert_eq!(err.code, INTERNAL_ERROR);
    assert!(err.message.contains("this node's public keys"));
}

#[tokio::test]
async fn test_peer_pubkey_no_network() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new("peer.pubkey", serde_json::json!({"node_id": "abc123"}));
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_some());
    let err = resp.error.expect("test: error");
    assert_eq!(err.code, INTERNAL_ERROR);
    assert!(err.message.contains("no network manager"));
}

#[tokio::test]
async fn test_peer_pubkey_missing_params() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new("peer.pubkey", serde_json::json!({}));
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_some());
    let err = resp.error.expect("test: error");
    assert_eq!(err.code, INVALID_PARAMS);
    assert!(err.message.contains("node_id"));
}

#[tokio::test]
async fn test_identity_pubkey_with_keys() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let keys = crate::bootstrap::identity_dir(dir.path());
    std::fs::create_dir_all(&keys).expect("test: mkdir");
    std::fs::write(keys.join("falcon_pubkey.der"), [0xAA; 32]).expect("test: falcon");
    std::fs::write(keys.join("kyber_pubkey.der"), [0xBB; 64]).expect("test: kyber");

    let state = test_state_in(dir.path().into()).await;
    let shown = handle_identity_pubkey(&state).expect("test: pubkey");
    assert_eq!(shown["node_id"], state.node_id);
    assert_eq!(shown["falcon_pubkey"], hex::encode([0xAA; 32]));
    assert_eq!(shown["kyber_pubkey_bytes"], 64);
}
