// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Messages between nodes, encrypted to the recipient.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::client::HyperMeshClient;
use crate::error::SdkError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub message_id: String,
    pub sender_node_id: String,
    pub recipient_node_id: String,
    /// `None` if it could not be decrypted.
    pub body: Option<String>,
    pub content_type: String,
    pub reply_to: Option<String>,
    /// Unix time.
    pub created_at: i64,
}

/// See [`HyperMeshClient::message`].
#[derive(Debug, Clone, Copy)]
pub struct MessageApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl MessageApi<'_> {
    /// Send text to a connected node. Returns the message's id.
    pub async fn send(self, recipient: &str, body: &str) -> Result<String, SdkError> {
        #[derive(Deserialize)]
        struct Sent {
            message_id: String,
        }
        let params = json!({ "recipient": recipient, "body": body });
        let sent: Sent = self.client.call("message.send", params).await?;
        Ok(sent.message_id)
    }

    /// Up to `limit` messages that this node received.
    pub async fn inbox(self, limit: usize) -> Result<Vec<Message>, SdkError> {
        let params = json!({ "limit": limit });
        self.client
            .call_list("message.inbox", params, "messages")
            .await
    }

    /// The newest `limit` messages exchanged with `peer`, oldest first.
    pub async fn history(self, peer: &str, limit: usize) -> Result<Vec<Message>, SdkError> {
        let params = json!({ "peer": peer, "limit": limit });
        self.client
            .call_list("message.history", params, "messages")
            .await
    }
}
