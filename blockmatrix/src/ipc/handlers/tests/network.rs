use super::*;
use crate::ipc::protocol::RpcRequest;

async fn call(method: &str, params: serde_json::Value) -> Result<serde_json::Value, String> {
    let state = crate::ipc::handlers::tests::test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);
    let reply = handler.dispatch(RpcRequest::new(method, params)).await;
    match reply.error {
        Some(error) => Err(error.message),
        None => Ok(reply.result.expect("test: result")),
    }
}

#[tokio::test]
async fn a_node_without_a_network_has_no_peers_and_connects_to_none() {
    let peers = call("network.peers", serde_json::json!({})).await;
    assert_eq!(peers.expect("test: peers")["count"], 0);
    let address = serde_json::json!({ "address": "[::1]:9292" });
    let refused = call("network.connect", address).await;
    assert!(refused
        .expect_err("test: connect")
        .contains("without a network"));
}
