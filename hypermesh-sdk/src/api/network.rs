// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Peers: whom this node is connected to, and whom it keeps out.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::topology::Coordinate;
use crate::client::HyperMeshClient;
use crate::error::SdkError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Peer {
    pub node_id: String,
    pub address: String,
    pub coordinate: Coordinate,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Peers {
    /// Connected now.
    pub peers: Vec<Peer>,
    /// Told to connect to, and not answering so far.
    pub calling: Vec<Called>,
    /// Node ids of those kept disconnected.
    pub dropped: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Called {
    pub address: String,
    /// The only node accepted there; `None` until one has answered.
    pub node_id: Option<String>,
}

/// See [`HyperMeshClient::network`].
#[derive(Debug, Clone, Copy)]
pub struct NetworkApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl NetworkApi<'_> {
    pub async fn peers(self) -> Result<Peers, SdkError> {
        self.client.call("network.peers", json!({})).await
    }

    /// Connect to the node at `address` (`[ipv6]:port`) and keep the link, also after a restart.
    /// With a `node_id` no other node is accepted there. Returns the node id. If nobody answers,
    /// the error is [`Why::NotReachable`](crate::Why), and the node goes on calling.
    pub async fn connect(self, address: &str, node_id: Option<&str>) -> Result<String, SdkError> {
        #[derive(Deserialize)]
        struct Connected {
            node_id: String,
        }
        let params = json!({ "address": address, "node_id": node_id });
        let peer: Connected = self.client.call("network.connect", params).await?;
        Ok(peer.node_id)
    }

    /// Disconnect from a peer and stay disconnected, also after a restart,
    /// until [`Self::connect`]. Returns whether it was connected.
    pub async fn disconnect(self, node_id: &str) -> Result<bool, SdkError> {
        #[derive(Deserialize)]
        struct Disconnected {
            was_connected: bool,
        }
        let params = json!({ "node_id": node_id });
        let peer: Disconnected = self.client.call("network.disconnect", params).await?;
        Ok(peer.was_connected)
    }

    /// Give up calling whoever is at `address`, and disconnect from the peer there, if any.
    pub async fn disconnect_at(self, address: &str) -> Result<(), SdkError> {
        let params = json!({ "address": address });
        self.client.raw_call("network.disconnect", params).await?;
        Ok(())
    }
}
