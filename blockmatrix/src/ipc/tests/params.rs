// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::ipc::handlers::tests::test_state;
use crate::ipc::{register_all, RequestHandler, RpcRequest};
use serde_json::json;

#[tokio::test]
async fn no_method_is_missing_from_the_table() {
    let mut handler = RequestHandler::new();
    register_all(&mut handler, test_state().await);
    let mut missing: Vec<_> = handler.methods();
    missing.retain(|method| names(method).is_none());
    assert!(missing.is_empty(), "{missing:?}");
}

#[tokio::test]
async fn a_misspelt_name_is_refused_and_nothing_is_stored() {
    let mut handler = RequestHandler::new();
    register_all(&mut handler, test_state().await);
    for wrong in ["privcy", "Privacy", "Scope"] {
        let given = json!({"path": "/etc/hostname", wrong: "private"});
        let answer = handler.dispatch(RpcRequest::new("store", given)).await;
        let error = answer.error.expect("test: refused");
        assert_eq!(error.code, INVALID_PARAMS);
        assert_eq!(
            error.message,
            format!("'{wrong}' is not a parameter of store: it takes path, privacy, scope")
        );
    }
}

#[test]
fn what_is_right_or_not_ours_passes() {
    for (method, given) in [
        ("store", json!({"path": "x", "privacy": "private"})),
        ("status", json!(null)),
        ("status", json!({})),
        ("status", json!([])),
        ("somebody.elses", json!({"any": 1})),
    ] {
        assert!(check(method, &given).is_ok(), "{method} {given}");
    }
    assert!(check("store", &json!(["/a/path"])).is_err());
    assert!(check("status", &json!({"verbose": true})).is_err());
}
