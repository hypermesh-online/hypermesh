// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Subcommands that are one call to the running daemon each.

use anyhow::{Context, Result};

use crate::cli::{
    CaesarAction, CatalogAction, GatewayAction, MessageAction, NGaugeAction, PeerAction,
    ShareAction, TrustchainAction,
};
use crate::commands::connect::service_ipc_call;

pub(crate) async fn dispatch_caesar(action: CaesarAction, json: bool) -> Result<()> {
    match action {
        CaesarAction::Wallet => {
            service_ipc_call("caesar.wallet", serde_json::json!({}), json).await?;
        }
        CaesarAction::Balance => {
            service_ipc_call("caesar.balance", serde_json::json!({}), json).await?;
        }
        CaesarAction::Transactions { limit } => {
            service_ipc_call(
                "caesar.transactions",
                serde_json::json!({"limit": limit}),
                json,
            )
            .await?;
        }
        CaesarAction::Rewards => {
            service_ipc_call("caesar.rewards", serde_json::json!({}), json).await?;
        }
        CaesarAction::Route {
            destination,
            amount,
        } => {
            service_ipc_call(
                "caesar.route_packet",
                serde_json::json!({
                    "destination": destination,
                    "amount_grams": amount,
                }),
                json,
            )
            .await?;
        }
        CaesarAction::Governor => {
            service_ipc_call("caesar.governor_params", serde_json::json!({}), json).await?;
        }
    }
    Ok(())
}

pub(crate) async fn dispatch_trustchain(action: TrustchainAction, json: bool) -> Result<()> {
    let (method, params) = match action {
        TrustchainAction::Certs => ("trustchain.certs", serde_json::json!({})),
        TrustchainAction::Issue {
            asset,
            from,
            names,
            addresses,
        } => (
            "trustchain.issue",
            serde_json::json!({
                "asset_id": asset,
                "owner": from,
                "names": names,
                "addresses": addresses,
            }),
        ),
        TrustchainAction::Validate { file } => {
            let certificate = std::fs::read_to_string(&file)
                .with_context(|| format!("read {}", file.display()))?;
            (
                "trustchain.validate",
                serde_json::json!({"certificate": certificate}),
            )
        }
        TrustchainAction::Revoke { serial, reason } => (
            "trustchain.revoke",
            serde_json::json!({"serial": serial, "reason": reason}),
        ),
        TrustchainAction::Log { node } => ("trustchain.log", serde_json::json!({"owner": node})),
        TrustchainAction::Zones => ("dns.list", serde_json::json!({})),
    };
    service_ipc_call(method, params, json).await
}

pub(crate) async fn dispatch_ngauge(action: NGaugeAction, json: bool) -> Result<()> {
    match action {
        NGaugeAction::Capacity => {
            service_ipc_call("ngauge.capacity", serde_json::json!({}), json).await?;
        }
        NGaugeAction::Traffic => {
            service_ipc_call("ngauge.traffic", serde_json::json!({}), json).await?;
        }
        NGaugeAction::Marketplace => {
            service_ipc_call("ngauge.marketplace", serde_json::json!({}), json).await?;
        }
        NGaugeAction::Metrics => {
            service_ipc_call("ngauge.node_metrics", serde_json::json!({}), json).await?;
        }
        NGaugeAction::Leases => {
            service_ipc_call("ngauge.leases", serde_json::json!({}), json).await?;
        }
    }
    Ok(())
}

pub(crate) async fn dispatch_catalog(action: CatalogAction, json: bool) -> Result<()> {
    let (method, params) = match action {
        CatalogAction::Browse => (
            "catalog.search",
            serde_json::json!({"query": "", "limit": 1000}),
        ),
        CatalogAction::Search { query } => ("catalog.search", serde_json::json!({"query": query})),
        CatalogAction::Info { name } => ("catalog.get", serde_json::json!({"type": name})),
        CatalogAction::Publish {
            name,
            schema,
            version,
            description,
            dependencies,
        } => {
            let text = std::fs::read_to_string(&schema)
                .with_context(|| format!("read {}", schema.display()))?;
            let schema: serde_json::Value = serde_json::from_str(&text)
                .with_context(|| format!("{} is not JSON", schema.display()))?;
            let draft = serde_json::json!({
                "name": name,
                "version": version,
                "schema": schema,
                "description": description,
                "dependencies": dependencies,
            });
            ("catalog.publish", draft)
        }
    };
    service_ipc_call(method, params, json).await
}

pub(crate) async fn dispatch_peer(action: PeerAction, json: bool) -> Result<()> {
    let (method, params) = match action {
        PeerAction::List => ("network.peers", serde_json::json!({})),
        PeerAction::Connect { address, node_id } => (
            "network.connect",
            serde_json::json!({ "address": address, "node_id": node_id }),
        ),
        PeerAction::Disconnect { node_id } => (
            "network.disconnect",
            serde_json::json!({ "node_id": node_id }),
        ),
    };
    service_ipc_call(method, params, json).await
}

pub(crate) async fn dispatch_gateway(action: GatewayAction, json: bool) -> Result<()> {
    match action {
        GatewayAction::Transfer { asset_id, from, to } => {
            service_ipc_call(
                "gateway.transfer",
                serde_json::json!({
                    "asset_id": asset_id,
                    "source_scope": from,
                    "target_scope": to,
                }),
                json,
            )
            .await?;
        }
        GatewayAction::Status { transfer_id } => {
            service_ipc_call(
                "gateway.status",
                serde_json::json!({"transfer_id": transfer_id}),
                json,
            )
            .await?;
        }
        GatewayAction::List => {
            service_ipc_call("gateway.list", serde_json::json!({}), json).await?;
        }
    }
    Ok(())
}

pub(crate) async fn dispatch_share(action: ShareAction, json: bool) -> Result<()> {
    match action {
        ShareAction::Send {
            asset_id,
            with,
            valid_for,
        } => {
            service_ipc_call(
                "share.send",
                serde_json::json!({
                    "asset_id": asset_id,
                    "recipient": with,
                    "valid_secs": valid_for,
                }),
                json,
            )
            .await?;
        }
        ShareAction::Revoke { asset_id, with } => {
            service_ipc_call(
                "share.revoke",
                serde_json::json!({ "asset_id": asset_id, "recipient": with }),
                json,
            )
            .await?;
        }
        ShareAction::Inbox { limit } => {
            service_ipc_call("share.inbox", serde_json::json!({"limit": limit}), json).await?;
        }
        ShareAction::Accept { invite_id } => {
            service_ipc_call(
                "share.accept",
                serde_json::json!({"invite_id": invite_id}),
                json,
            )
            .await?;
        }
        ShareAction::Reject { invite_id } => {
            service_ipc_call(
                "share.reject",
                serde_json::json!({"invite_id": invite_id}),
                json,
            )
            .await?;
        }
        ShareAction::Pubkey => {
            service_ipc_call("identity.pubkey", serde_json::json!({}), json).await?;
        }
        ShareAction::PeerPubkey { node_id } => {
            service_ipc_call("peer.pubkey", serde_json::json!({"node_id": node_id}), json).await?;
        }
    }
    Ok(())
}

pub(crate) async fn dispatch_message(action: MessageAction, json: bool) -> Result<()> {
    match action {
        MessageAction::Send {
            to,
            body,
            content_type,
            reply_to,
        } => {
            let mut params = serde_json::json!({
                "recipient": to,
                "body": body,
                "content_type": content_type,
            });
            if let Some(ref rt) = reply_to {
                params["reply_to"] = serde_json::Value::String(rt.clone());
            }
            service_ipc_call("message.send", params, json).await?;
        }
        MessageAction::Inbox { limit } => {
            service_ipc_call("message.inbox", serde_json::json!({"limit": limit}), json).await?;
        }
        MessageAction::History { peer, limit } => {
            service_ipc_call(
                "message.history",
                serde_json::json!({"peer": peer, "limit": limit}),
                json,
            )
            .await?;
        }
        MessageAction::Read { message_id } => {
            service_ipc_call(
                "message.read",
                serde_json::json!({"message_id": message_id}),
                json,
            )
            .await?;
        }
    }
    Ok(())
}
