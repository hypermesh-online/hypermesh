// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What NGauge knows of this node and its peers ([`crate::network::load`]).
//!
//! `ngauge.capacity`: how busy they are and what they keep and would keep for others.
//! `ngauge.traffic`: what passes the machine's network interfaces and the links to its peers.
//! `ngauge.public`: what this node tells anybody. A gateway asks this one.
//!
//! What was not measured is `null`.

use std::sync::Arc;

use serde_json::{json, Value};

use super::stoq;
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::RpcError;
use crate::ipc::state::DaemonState;
use crate::network::NetworkNode;

pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    let s = state.clone();
    let capacity = move |_| {
        let s = s.clone();
        Box::pin(async move { handle_capacity(&s).await }) as _
    };
    handler.register("ngauge.capacity", Arc::new(capacity));
    let s = state.clone();
    let traffic = move |_| {
        let s = s.clone();
        Box::pin(async move { handle_traffic(&s).await }) as _
    };
    handler.register("ngauge.traffic", Arc::new(traffic));
    let s = state.clone();
    let public = move |_| {
        let s = s.clone();
        Box::pin(async move { handle_public(&s).await }) as _
    };
    handler.register("ngauge.public", Arc::new(public));
}

async fn handle_capacity(state: &DaemonState) -> Result<Value, RpcError> {
    let own = state.network.as_ref().and_then(|net| net.measured());
    let own = own.map(|measured| measured.load);
    let peers = stoq::peers(state).await;
    Ok(json!({
        "node_id": state.node_id,
        "shards_stored": state.shard_store.count().await,
        "load": own,
        "peers": peers.iter().filter_map(peer_load).collect::<Vec<_>>(),
    }))
}

/// What a peer said of itself. One that has said nothing lately is left out.
fn peer_load(peer: &NetworkNode) -> Option<Value> {
    let heard = peer.current_load()?;
    Some(json!({
        "node_id": peer.node_id,
        "load": heard.load,
        "age_secs": heard.at.elapsed().as_secs(),
    }))
}

async fn handle_traffic(state: &DaemonState) -> Result<Value, RpcError> {
    let own = state.network.as_ref().and_then(|net| net.measured());
    let peers = stoq::peers(state).await;
    Ok(json!({
        "node_id": state.node_id,
        "received_bytes_per_sec": own.as_ref().and_then(|own| own.received_per_sec),
        "sent_bytes_per_sec": own.as_ref().and_then(|own| own.sent_per_sec),
        "links": peers.iter().filter_map(stoq::link).collect::<Vec<_>>(),
    }))
}

async fn handle_public(state: &DaemonState) -> Result<Value, RpcError> {
    let told = match &state.network {
        Some(network) => network.public_load().await,
        None => None,
    };
    Ok(match told {
        Some(frame) => json!({ "found": true, "frame": frame }),
        None => json!({ "found": false }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::protocol::RpcRequest;

    async fn ask(method: &str) -> Value {
        let state = super::super::tests::test_state().await;
        let mut handler = RequestHandler::new();
        register(&mut handler, &state);
        let answer = handler.dispatch(RpcRequest::new(method, json!({}))).await;
        assert!(answer.error.is_none(), "{:?}", answer.error);
        answer.result.expect("test: an answer")
    }

    #[tokio::test]
    async fn a_node_that_has_measured_nothing_says_so() {
        let capacity = ask("ngauge.capacity").await;
        assert_eq!(capacity["load"], Value::Null);
        assert_eq!(
            (&capacity["shards_stored"], &capacity["peers"]),
            (&json!(0), &json!([]))
        );
        let traffic = ask("ngauge.traffic").await;
        assert_eq!(traffic["received_bytes_per_sec"], Value::Null);
        assert_eq!(traffic["links"], json!([]));
        assert_eq!(ask("ngauge.public").await, json!({ "found": false }));
    }
}
