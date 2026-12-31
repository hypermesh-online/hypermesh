// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Sharing: giving another node the key to a private asset, for a time.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::client::HyperMeshClient;
use crate::error::SdkError;

/// An invite that was sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sent {
    pub invite_id: String,
    pub asset_id: String,
    pub recipient: String,
    /// `false` for a public asset, which has no key.
    pub encrypted: bool,
    /// How long the recipient's key is good for before it has to be renewed.
    pub key_valid_secs: Option<u64>,
    /// `false` if the recipient is not connected: the invite then goes out once it is.
    pub delivered: bool,
}

/// An invite this node received.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Invite {
    pub invite_id: String,
    pub asset_id: String,
    pub asset_name: String,
    pub asset_size: u64,
    pub sender_node_id: String,
    pub encrypted: bool,
    /// Unix time.
    pub created_at: i64,
}

/// See [`HyperMeshClient::share`].
#[derive(Debug, Clone, Copy)]
pub struct ShareApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl ShareApi<'_> {
    /// Let `recipient` read an asset of this node. Its key is good for
    /// `valid_for` (24 hours if `None`), and is renewed until
    /// [`Self::revoke`]. The recipient has to accept.
    pub async fn send(
        self,
        asset_id: &str,
        recipient: &str,
        valid_for: Option<Duration>,
    ) -> Result<Sent, SdkError> {
        let mut params = json!({ "asset_id": asset_id, "recipient": recipient });
        if let Some(valid_for) = valid_for {
            params["valid_secs"] = valid_for.as_secs().into();
        }
        self.client.call("share.send", params).await
    }

    /// Stop renewing the recipient's key. One it still holds works until it
    /// runs out. Returns whether there was anything to stop.
    pub async fn revoke(self, asset_id: &str, recipient: &str) -> Result<bool, SdkError> {
        #[derive(Deserialize)]
        struct Revoked {
            revoked: bool,
        }
        let params = json!({ "asset_id": asset_id, "recipient": recipient });
        let done: Revoked = self.client.call("share.revoke", params).await?;
        Ok(done.revoked)
    }

    /// The invites waiting for an answer.
    pub async fn inbox(self) -> Result<Vec<Invite>, SdkError> {
        self.client
            .call_list("share.inbox", json!({}), "invites")
            .await
    }

    /// Accept an invite and get the key. The sender has to be connected.
    pub async fn accept(self, invite_id: &str) -> Result<(), SdkError> {
        let params = json!({ "invite_id": invite_id });
        self.client.raw_call("share.accept", params).await.map(drop)
    }

    pub async fn reject(self, invite_id: &str) -> Result<(), SdkError> {
        let params = json!({ "invite_id": invite_id });
        self.client.raw_call("share.reject", params).await.map(drop)
    }
}
