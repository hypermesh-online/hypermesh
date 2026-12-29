// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The names of what each method takes.
//!
//! A name that a method does not know is refused before the method runs: `"privcy": "private"` must
//! not leave a file public because nobody looked at it.

use serde_json::Value;

use crate::ipc::protocol::{RpcError, INVALID_PARAMS};

#[cfg(test)]
#[path = "tests/params.rs"]
mod tests;

/// What `method` takes. `None` for one that is not the node's own.
fn names(method: &str) -> Option<&'static [&'static str]> {
    Some(match method {
        "ping" | "shutdown" | "status" => &[],
        "store" => &["path", "privacy", "scope"],
        "fetch" => &["asset_id", "output"],

        "asset.info" | "asset.read" => &["asset_id"],
        "asset.register" => &["category", "content", "metadata", "type_name"],
        "asset.write" => &["type", "payload", "privacy", "scope"],
        "shard.fetch" => &["shard_id"],

        "share.send" => &["asset_id", "recipient", "asset_name", "valid_secs"],
        "share.revoke" => &["asset_id", "recipient"],
        "share.accept" | "share.reject" => &["invite_id"],
        "share.inbox" | "message.inbox" => &["limit"],
        "message.send" => &["recipient", "body", "content_type", "reply_to"],
        "message.history" => &["peer", "limit"],
        "message.read" => &["message_id"],

        "network.connect" => &["address", "node_id"],
        "network.disconnect" => &["node_id"],
        "peer.pubkey" => &["node_id", "name"],

        "dns.register" => &["name", "addr", "asset"],
        "dns.resolve" => &["name", "owner"],
        "dns.foundation_grant" => &[
            "domain",
            "recipient_pubkey",
            "valid_until_secs",
            "dues_paid_until_secs",
        ],
        "domain.register" => &["name", "privacy"],
        "domain.join" => &["domain", "invitation"],

        "trustchain.issue" => &["asset_id", "owner", "addresses", "names"],
        "trustchain.validate" => &["certificate"],
        "trustchain.revoke" => &["serial", "reason"],
        "trustchain.log" => &["owner"],
        "trustchain.public" => &["log", "serial", "name"],

        "catalog.publish" => &[
            "name",
            "version",
            "schema",
            "dependencies",
            "description",
            "tags",
            "license",
        ],
        "catalog.get" => &["type"],
        "catalog.search" => &["query", "limit", "recursive", "max_neighbors"],
        "catalog.dependencies" => &["type_hash", "type_name"],
        "package.publish" => &["folder", "allow_secrets"],
        "package.install" => &["into", "package", "version", "update"],
        "package.info" => &["package"],

        "caesar.request" => &[
            "from",
            "asset",
            "quantity",
            "amount",
            "publish",
            "note",
            "valid_minutes",
        ],
        "caesar.pay" | "caesar.cancel" | "caesar.show" => &["id"],
        "caesar.prices" => &["asset", "limit"],

        "config.get" => &["key"],
        "config.set" => &["key", "value"],
        "dashboard.deploy" => &["name", "manifest_toml", "files"],
        "dashboard.info" => &["name"],
        "system.check_update" => &["channel"],
        "system.apply_update" => &["version", "target", "install_path", "binary", "channel"],
        "auth.create_session" => &["device_pubkey", "requested_capabilities", "ttl_secs"],
        "auth.revoke_session" => &["session_id"],

        "blockchain.block" => &["index"],
        "chain.lookup_cross_receipt" | "gateway.status" => &["transfer_id"],
        "gateway.transfer" => &["asset_id", "source_scope", "target_scope"],
        "gateway.initiate_transfer" => &[
            "asset_id",
            "target_chain_id",
            "target_peer",
            "target_scope",
            "shard_manifest",
        ],
        "topology.neighbors" => &["radius"],
        "topology.path" | "topology.routing_cost" => {
            &["from_x", "from_y", "from_z", "to_x", "to_y", "to_z"]
        }

        "asset.list"
        | "auth.list_sessions"
        | "blockchain.height"
        | "blockchain.validate"
        | "caesar.list"
        | "caesar.overview"
        | "config.show"
        | "dashboard.list"
        | "dns.list"
        | "dns.reserved"
        | "domain.list"
        | "gateway.list"
        | "identity.pubkey"
        | "intelligence.stats"
        | "network.peers"
        | "ngauge.capacity"
        | "ngauge.public"
        | "ngauge.traffic"
        | "package.list"
        | "stoq.connections"
        | "stoq.stats"
        | "topology.info"
        | "trustchain.certs"
        | "trustchain.federation"
        | "trustchain.identity"
        | "trustchain.status" => &[],
        _ => return None,
    })
}

/// Refuse what `method` would not look at.
pub(super) fn check(method: &str, params: &Value) -> Result<(), RpcError> {
    let Some(known) = names(method) else {
        return Ok(());
    };
    let refuse = |what: String| {
        let takes = match known {
            [] => "it takes none".to_string(),
            _ => format!("it takes {}", known.join(", ")),
        };
        Err(RpcError {
            code: INVALID_PARAMS,
            message: format!("{what} {method}: {takes}"),
            data: None,
        })
    };
    match params {
        Value::Null => Ok(()),
        Value::Object(given) => match given.keys().find(|name| !known.contains(&name.as_str())) {
            Some(unknown) => refuse(format!("'{unknown}' is not a parameter of")),
            None => Ok(()),
        },
        Value::Array(given) if given.is_empty() => Ok(()),
        _ => refuse("parameters are given by name to".to_string()),
    }
}
