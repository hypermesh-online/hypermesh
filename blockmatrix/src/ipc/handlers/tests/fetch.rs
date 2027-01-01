// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::ipc::protocol::RpcRequest;

async fn call(
    state: &Arc<DaemonState>,
    params: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let mut handler = RequestHandler::new();
    register(&mut handler, state);
    let reply = handler.dispatch(RpcRequest::new("fetch", params)).await;
    match reply.error {
        Some(error) => Err(error.message),
        None => Ok(reply.result.expect("test: result")),
    }
}

#[tokio::test]
async fn an_unknown_asset_and_a_path_are_errors() {
    let state = crate::ipc::handlers::tests::test_state().await;
    let unknown = call(&state, serde_json::json!({ "asset_id": "ab".repeat(32) })).await;
    assert!(unknown
        .expect_err("test: unknown")
        .contains("not known to this node"));

    let path = serde_json::json!({ "asset_id": "a", "output": "/etc/passwd" });
    let refused = call(&state, path).await.expect_err("test: a path");
    assert!(refused.contains("'output' is not a parameter"), "{refused}");
}
