// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::ipc::handlers::tests::test_state;
use crate::ipc::protocol::RpcRequest;
use crate::ipc::protocol::INVALID_PARAMS;

#[tokio::test]
async fn test_asset_list() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new("asset.list", serde_json::json!({}));
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none());
    let result = resp.result.expect("test: result");
    assert!(result["count"].is_number());
}

#[tokio::test]
async fn test_asset_info_not_found() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "asset.info",
        serde_json::json!({"asset_id": "nonexistent-id"}),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none());
    let result = resp.result.expect("test: result");
    assert_eq!(result["found"], false);
}

#[tokio::test]
async fn test_asset_info_missing_param() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new("asset.info", serde_json::json!({}));
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_some());
    let err = resp.error.expect("test: error present");
    assert_eq!(err.code, INVALID_PARAMS);
}

#[tokio::test]
async fn test_asset_register_application_type() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "asset.register",
        serde_json::json!({
            "category": "application",
            "type_name": "Message",
            "content": hex::encode(b"hello world"),
            "metadata": {"version": "1.0"},
        }),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none(), "unexpected error: {:?}", resp.error);
    let result = resp.result.expect("test: result");
    assert_eq!(result["status"], "registered");
    assert!(result["asset_id"].is_string());
    assert_eq!(result["block_index"], 1);
}

#[tokio::test]
async fn test_asset_register_system_type() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "asset.register",
        serde_json::json!({
            "category": "system",
            "type_name": "Dns",
            "content": hex::encode(b"dns-record-data"),
        }),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_none(), "unexpected error: {:?}", resp.error);
    let result = resp.result.expect("test: result");
    assert_eq!(result["status"], "registered");
    assert!(result["block_index"].is_number());
}

#[tokio::test]
async fn test_asset_register_missing_category() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new("asset.register", serde_json::json!({"content": "aabb"}));
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_some());
    let err = resp.error.expect("test: error present");
    assert_eq!(err.code, INVALID_PARAMS);
    assert!(err.message.contains("category"));
}

#[tokio::test]
async fn test_asset_register_missing_content() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "asset.register",
        serde_json::json!({"category": "application"}),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_some());
    let err = resp.error.expect("test: error present");
    assert_eq!(err.code, INVALID_PARAMS);
    assert!(err.message.contains("content"));
}

#[tokio::test]
async fn test_asset_register_invalid_category() {
    let state = test_state().await;
    let mut handler = RequestHandler::new();
    register(&mut handler, &state);

    let req = RpcRequest::new(
        "asset.register",
        serde_json::json!({
            "category": "bogus",
            "content": "aabb",
        }),
    );
    let resp = handler.dispatch(req).await;
    assert!(resp.error.is_some());
    let err = resp.error.expect("test: error present");
    assert_eq!(err.code, INVALID_PARAMS);
    assert!(err.message.contains("bogus"));
}

#[test]
fn test_parse_system_type() {
    assert!(matches!(parse_system_type("dns"), Ok(BaseSystemType::Dns)));
    assert!(matches!(parse_system_type("Cpu"), Ok(BaseSystemType::Cpu)));
    assert!(matches!(parse_system_type("GPU"), Ok(BaseSystemType::Gpu)));
    assert!(matches!(
        parse_system_type("Dashboard"),
        Ok(BaseSystemType::Dashboard)
    ));
    assert!(matches!(
        parse_system_type("identity"),
        Ok(BaseSystemType::Identity)
    ));
    assert!(matches!(
        parse_system_type("key_rotation"),
        Ok(BaseSystemType::KeyRotation)
    ));
    assert!(matches!(
        parse_system_type("invitation"),
        Ok(BaseSystemType::Invitation)
    ));
    assert!(matches!(
        parse_system_type("transmission"),
        Ok(BaseSystemType::Transmission)
    ));
    assert!(parse_system_type("nonexistent").is_err());
}
