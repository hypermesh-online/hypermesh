// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Tells a node that knows only this gateway how to join the network.
//!
//! The answer comes from the node running beside the gateway each time it is
//! asked, so it is never about a node that is not there.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use bytes::Bytes;
use http::{Response, StatusCode};
use hypermesh_lib::GatewayEntry;
use hypermesh_sdk::{ConnectionMode, HyperMeshClient, SdkError};
use tracing::warn;

/// The way in, as this gateway knows it.
pub struct NetworkEntry {
    node_socket: Option<PathBuf>,
    stoq_endpoint: Option<String>,
}

impl NetworkEntry {
    /// `node_socket` is where the node listens for commands (`None`: where the
    /// `hypermesh` command looks), `stoq_endpoint` the `host:port` at which the
    /// outside reaches it.
    pub fn new(node_socket: Option<PathBuf>, stoq_endpoint: Option<String>) -> Self {
        Self {
            node_socket,
            stoq_endpoint,
        }
    }

    /// Answer `GET` [`GatewayEntry::PATH`].
    pub async fn answer(&self) -> Result<Response<Bytes>> {
        let Some(stoq_endpoint) = &self.stoq_endpoint else {
            return unavailable("this gateway is not set up to let nodes in");
        };
        match self.node().await {
            Ok((network_id, node_id)) => {
                let entry = GatewayEntry {
                    network_id,
                    node_id,
                    stoq_endpoint: stoq_endpoint.clone(),
                };
                json(StatusCode::OK, serde_json::to_vec(&entry)?)
            }
            Err(e) => {
                warn!("The node behind this gateway: {e}");
                unavailable("the node behind this gateway is not running")
            }
        }
    }

    /// Whether the node behind this gateway answers.
    pub async fn node_is_up(&self) -> bool {
        self.node().await.is_ok()
    }

    /// Whether this gateway is set up to let nodes in.
    pub fn lets_nodes_in(&self) -> bool {
        self.stoq_endpoint.is_some()
    }

    async fn node(&self) -> Result<(String, String), SdkError> {
        let socket_path = self.node_socket.clone();
        let node = HyperMeshClient::connect(ConnectionMode::Local { socket_path }).await?;
        let node = node.with_timeout(Duration::from_secs(5));
        let status = node.node().status().await?;
        Ok((status.network_id, status.node_id))
    }
}

fn unavailable(why: &str) -> Result<Response<Bytes>> {
    let body = serde_json::json!({ "error": why });
    json(StatusCode::SERVICE_UNAVAILABLE, serde_json::to_vec(&body)?)
}

fn json(status: StatusCode, body: Vec<u8>) -> Result<Response<Bytes>> {
    Ok(Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .header("cache-control", "no-store")
        .body(body.into())?)
}
