// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Message IPC handlers: send, inbox, history, read.
//!
//! Exposes direct messaging operations over JSON-RPC 2.0.

use std::sync::Arc;

use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use crate::ipc::state::DaemonState;
use crate::messaging::message::{DirectMessage, LONGEST_BODY};
use crate::network::message_handlers::TAG_DIRECT_MESSAGE;
use anyhow::Context;
use hypermesh_lib::Why;

/// Register message-related IPC methods.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    // message.send
    {
        let s = state.clone();
        handler.register(
            "message.send",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_message_send(params, &s).await })
            }),
        );
    }

    // message.inbox
    {
        let s = state.clone();
        handler.register(
            "message.inbox",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_message_inbox(params, &s).await })
            }),
        );
    }

    // message.history
    {
        let s = state.clone();
        handler.register(
            "message.history",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_message_history(params, &s).await })
            }),
        );
    }

    // message.read
    {
        let s = state.clone();
        handler.register(
            "message.read",
            Arc::new(move |params| {
                let s = s.clone();
                Box::pin(async move { handle_message_read(params, &s).await })
            }),
        );
    }
}

/// Handle `message.send` -- encrypt, sign and deliver a direct message.
///
/// Succeeds only once the recipient has acknowledged it. There is no queue: a
/// recipient that is not connected is an error.
///
/// Params:
///   - `recipient` (string, required): Recipient node ID
///   - `body` (string, required): Plaintext message body
///   - `content_type` (string, optional): MIME type (default "text/plain")
///   - `reply_to` (string, optional): Parent message ID for threading
async fn handle_message_send(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let recipient = super::a_node(&params, "recipient")?;
    let body = required(&params, "body")?;
    let content_type = params["content_type"].as_str().unwrap_or("text/plain");
    let reply_to = params["reply_to"].as_str().map(String::from);

    let draft = DirectMessage::new(
        state.node_id.clone(),
        None,
        recipient.to_string(),
        content_type.to_string(),
        reply_to,
    );
    let message_id = draft.message_id.clone();
    deliver(state, draft, body.as_bytes())
        .await
        .context("message not delivered")?;

    Ok(serde_json::json!({
        "message_id": message_id,
        "recipient": recipient,
        "body_length": body.len(),
        "content_type": content_type,
        "status": "delivered",
    }))
}

async fn deliver(state: &DaemonState, mut msg: DirectMessage, body: &[u8]) -> anyhow::Result<()> {
    let (Some(network), Some(store)) = (&state.network, &state.message_store) else {
        anyhow::bail!("this node is running without a network");
    };
    anyhow::ensure!(
        body.len() <= LONGEST_BODY,
        "a message has up to {LONGEST_BODY} bytes. Store a longer text as a file, and share that"
    );
    let identity = state.keys().identity()?;
    let recipient = msg.recipient_node_id.clone();
    let recipient_key = network
        .peer_encryption_key(&recipient)
        .await
        .ok_or_else(|| Why::NotReachable.says(format!("peer {recipient} is not connected")))?;

    msg.encrypt_body(body, &recipient_key)?;
    msg.sign(&identity)?;
    network
        .deliver_to_peer(&recipient, TAG_DIRECT_MESSAGE, &serde_json::to_vec(&msg)?)
        .await?;

    // Only the recipient can open what was sent, so our own copy is encrypted
    // to us.
    msg.encrypt_body(body, &identity.kyber_public_key)?;
    msg.sign(&identity)?;
    store.add(msg).await
}

/// Handle `message.inbox` -- list received messages, newest first.
///
/// Params (all optional):
///   - `limit` (u64): Max messages to return (default 20)
async fn handle_message_inbox(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let limit = params["limit"].as_u64().unwrap_or(20) as usize;
    let messages = match &state.message_store {
        Some(store) => store.list_for_recipient(&state.node_id).await,
        None => Vec::new(),
    };
    Ok(serde_json::json!({
        "messages": open_all(state, messages.iter().take(limit))?,
        "count": messages.len(),
        "limit": limit,
    }))
}

/// Handle `message.history` -- the latest messages with a peer, oldest first.
///
/// Params:
///   - `peer` (string, required): Peer node ID
///   - `limit` (u64, optional): Max messages to return (default 50)
async fn handle_message_history(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let peer = required(&params, "peer")?;
    let limit = params["limit"].as_u64().unwrap_or(50) as usize;
    let messages = match &state.message_store {
        Some(store) => store.history_with_peer(&state.node_id, peer).await,
        None => Vec::new(),
    };
    let older = messages.len().saturating_sub(limit);
    Ok(serde_json::json!({
        "peer": peer,
        "messages": open_all(state, messages.iter().skip(older))?,
        "count": messages.len(),
        "limit": limit,
    }))
}

/// Handle `message.read` -- retrieve a single message by ID.
///
/// Params:
///   - `message_id` (string, required): ID of the message to read
async fn handle_message_read(
    params: serde_json::Value,
    state: &DaemonState,
) -> Result<serde_json::Value, RpcError> {
    let message_id = required(&params, "message_id")?;
    let message = match &state.message_store {
        Some(store) => store.get(message_id).await,
        None => None,
    };
    let Some(message) = message else {
        let unknown = format!("no message {message_id} on this node");
        return Err(Why::NotFound.says(unknown).into());
    };
    let mut opened = open_all(state, std::iter::once(&message))?;
    Ok(opened.remove(0))
}

/// Decrypt messages for display. One that cannot be opened is still listed,
/// with a null body.
fn open_all<'a>(
    state: &DaemonState,
    messages: impl Iterator<Item = &'a DirectMessage>,
) -> Result<Vec<serde_json::Value>, RpcError> {
    let mut messages = messages.peekable();
    if messages.peek().is_none() {
        return Ok(Vec::new());
    }
    let identity = state
        .keys()
        .identity()
        .map_err(|e| failed(format!("load node identity: {e:#}")))?;
    let open = |msg: &DirectMessage| {
        let body = msg.decrypt_body(identity.kyber_secret_key_bytes()).ok();
        serde_json::json!({
            "message_id": msg.message_id,
            "sender_node_id": msg.sender_node_id,
            "sender_name": msg.sender_name,
            "recipient_node_id": msg.recipient_node_id,
            "body": body.map(|b| String::from_utf8_lossy(&b).into_owned()),
            "content_type": msg.content_type,
            "reply_to": msg.reply_to,
            "created_at": msg.created_at,
        })
    };
    Ok(messages.map(open).collect())
}

fn required<'a>(params: &'a serde_json::Value, name: &str) -> Result<&'a str, RpcError> {
    params[name].as_str().ok_or_else(|| RpcError {
        code: INVALID_PARAMS,
        message: format!("missing or invalid '{name}' parameter"),
        data: None,
    })
}

fn failed(message: String) -> RpcError {
    RpcError {
        code: INTERNAL_ERROR,
        message,
        data: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::handler::RequestHandler;
    use crate::ipc::protocol::RpcRequest;

    async fn test_state() -> Arc<DaemonState> {
        crate::ipc::handlers::tests::test_state().await
    }

    #[tokio::test]
    async fn test_message_send_params() {
        let state = test_state().await;
        let mut handler = RequestHandler::new();
        register(&mut handler, &state);

        // A message nobody received is an error, never a success.
        let req = RpcRequest::new(
            "message.send",
            serde_json::json!({
                "recipient": crate::ipc::handlers::tests::TEST_NODE_ID,
                "body": "Hello!",
            }),
        );
        let resp = handler.dispatch(req).await;
        let error = resp.error.expect("test: undeliverable message");
        assert!(error.message.contains("not delivered"), "{}", error.message);

        // Missing recipient
        let req = RpcRequest::new("message.send", serde_json::json!({"body": "hi"}));
        let resp = handler.dispatch(req).await;
        assert!(resp.error.is_some());
        assert!(resp
            .error
            .expect("test: error")
            .message
            .contains("recipient"),);

        // Missing body
        let to = crate::ipc::handlers::tests::TEST_NODE_ID;
        let req = RpcRequest::new("message.send", serde_json::json!({"recipient": to}));
        let resp = handler.dispatch(req).await;
        assert!(resp.error.is_some());
        assert!(resp.error.expect("test: error").message.contains("body"),);
    }

    #[tokio::test]
    async fn test_message_inbox_empty() {
        let state = test_state().await;
        let mut handler = RequestHandler::new();
        register(&mut handler, &state);

        let req = RpcRequest::new("message.inbox", serde_json::json!({}));
        let resp = handler.dispatch(req).await;
        assert!(resp.error.is_none());
        let result = resp.result.expect("test: result");
        assert_eq!(result["count"], 0);
        assert!(result["messages"].is_array());
    }

    #[tokio::test]
    async fn test_message_history_params() {
        let state = test_state().await;
        let mut handler = RequestHandler::new();
        register(&mut handler, &state);

        // Success
        let req = RpcRequest::new(
            "message.history",
            serde_json::json!({"peer": "alice", "limit": 10}),
        );
        let resp = handler.dispatch(req).await;
        assert!(resp.error.is_none());
        let result = resp.result.expect("test: result");
        assert_eq!(result["peer"], "alice");
        assert_eq!(result["limit"], 10);

        // Missing peer
        let req = RpcRequest::new("message.history", serde_json::json!({}));
        let resp = handler.dispatch(req).await;
        assert!(resp.error.is_some());
        assert!(resp.error.expect("test: error").message.contains("peer"),);
    }

    #[tokio::test]
    async fn test_message_read_params() {
        let state = test_state().await;
        let mut handler = RequestHandler::new();
        register(&mut handler, &state);

        // One that this node does not have
        let req = RpcRequest::new(
            "message.read",
            serde_json::json!({"message_id": "msg-abc123"}),
        );
        let resp = handler.dispatch(req).await;
        let error = resp.error.expect("test: error");
        assert_eq!(error.code, Why::NotFound.code());

        // Missing message_id
        let req = RpcRequest::new("message.read", serde_json::json!({}));
        let resp = handler.dispatch(req).await;
        assert!(resp.error.is_some());
        assert!(resp
            .error
            .expect("test: error")
            .message
            .contains("message_id"),);
    }
}
