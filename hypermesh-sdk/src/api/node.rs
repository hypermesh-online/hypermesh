// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The node itself.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::topology::Coordinate;
use crate::client::HyperMeshClient;
use crate::error::SdkError;

/// What the node says about itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeStatus {
    /// BLAKE3 (hex) of the node's public signing key.
    pub node_id: String,
    /// The network it belongs to: it exchanges assets with peers of the same.
    pub network_id: String,
    pub coordinate: Coordinate,
    /// `Private`, `Public` or `Anonymous`: how the node connects to others,
    /// and the privacy of assets that do not name their own.
    pub privacy_mode: String,
    /// The number of its chain's newest block.
    pub chain_height: u64,
    /// How many peers are connected.
    pub peers: usize,
    pub lending: Lending,
    pub uptime_secs: u64,
}

/// How much of its disk the node lends to its peers (`lend.storage`, `lend.peers`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lending {
    /// What peers have stored so far.
    pub used_bytes: u64,
    /// What they may store in all.
    pub limit_bytes: u64,
}

/// See [`HyperMeshClient::node`].
#[derive(Debug, Clone, Copy)]
pub struct NodeApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl NodeApi<'_> {
    pub async fn status(self) -> Result<NodeStatus, SdkError> {
        self.client.call("status", json!({})).await
    }
}
