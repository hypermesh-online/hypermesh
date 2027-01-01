// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What the node beside this gateway has to say to the outside: how to join its
//! network, and what anybody may know of its certificates, names and load.
//!
//! The node is asked each time, so an answer is never about one that is not
//! there. What is public, it decides itself (`node.public`, `trustchain.public`,
//! `ngauge.public`); it needs to answer the gateway nothing else.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use bytes::Bytes;
use http::{Method, Response, StatusCode};
use hypermesh_lib::GatewayEntry;
use hypermesh_sdk::{ConnectionMode, HyperMeshClient, SdkError};
use ngauge::streaming::MetricsFrame;
use serde_json::{json, Value};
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
                answer(StatusCode::OK, serde_json::to_vec(&entry)?)
            }
            Err(e) => {
                warn!("The node behind this gateway: {e}");
                unavailable("the node behind this gateway is not running")
            }
        }
    }

    /// Answer a request under `/api/v1/trustchain`; `None` if it is not one for the node.
    pub async fn trust(
        &self,
        method: &Method,
        uri: &http::Uri,
        body: Option<&Bytes>,
    ) -> Option<Result<Response<Bytes>>> {
        let question = question(method, uri, body)?;
        Some(match question {
            Ok(question) => self.ask(question).await,
            Err(why) => refuse(StatusCode::BAD_REQUEST, why),
        })
    }

    async fn ask(&self, question: Value) -> Result<Response<Bytes>> {
        let said = match self.connect().await {
            Ok(node) => node.raw_call("trustchain.public", question).await,
            Err(e) => Err(e),
        };
        match said {
            Ok(said) if said["found"] == false => refuse(StatusCode::NOT_FOUND, "not found"),
            Ok(said) => answer(StatusCode::OK, serde_json::to_vec(&said)?),
            Err(e) => {
                warn!("The node behind this gateway: {e}");
                unavailable("the node behind this gateway does not answer")
            }
        }
    }

    /// What the node tells anybody about how busy it is, if it does.
    pub async fn load(&self) -> Option<MetricsFrame> {
        let node = self.connect().await.ok()?;
        let mut said = node.raw_call("ngauge.public", json!({})).await.ok()?;
        serde_json::from_value(said["frame"].take()).ok()
    }

    /// Whether the node behind this gateway answers.
    pub async fn node_is_up(&self) -> bool {
        self.node().await.is_ok()
    }

    /// Whether this gateway is set up to let nodes in.
    pub fn lets_nodes_in(&self) -> bool {
        self.stoq_endpoint.is_some()
    }

    async fn connect(&self) -> Result<HyperMeshClient, SdkError> {
        let socket_path = self.node_socket.clone();
        let node = HyperMeshClient::connect(ConnectionMode::Local { socket_path }).await?;
        Ok(node.with_timeout(Duration::from_secs(5)))
    }

    async fn node(&self) -> Result<(String, String), SdkError> {
        let node = self.connect().await?;
        let said = node.raw_call("node.public", json!({})).await?;
        let named = |field: &str| said[field].as_str().map(str::to_string);
        let named = named("network_id").zip(named("node_id"));
        named.ok_or_else(|| SdkError::Serialization("it does not say who it is".into()))
    }
}

/// What a request asks the node, or why it cannot be asked.
fn question(
    method: &Method,
    uri: &http::Uri,
    body: Option<&Bytes>,
) -> Option<Result<Value, &'static str>> {
    let path = uri.path().strip_prefix("/api/v1/trustchain/")?;
    if method == Method::POST && path == "dns/resolve" {
        let asked = body.and_then(|body| serde_json::from_slice::<Value>(body).ok());
        let name = asked.and_then(|asked| Some(asked["domain"].as_str()?.to_string()));
        let name = name.ok_or("the body must be {\"domain\": \"<name>\"}");
        return Some(name.map(|name| json!({ "name": name })));
    }
    if method != Method::GET {
        return None;
    }
    Some(match path {
        "status" => Ok(json!({})),
        "certificates" => {
            let query = uri.query().unwrap_or("from=0");
            let from = query.strip_prefix("from=").and_then(|n| n.parse().ok());
            let from: Result<u64, _> = from.ok_or("the query must be from=<number>");
            from.map(|from| json!({ "log": from }))
        }
        path => Ok(json!({ "serial": path.strip_prefix("certificates/")? })),
    })
}

fn unavailable(why: &str) -> Result<Response<Bytes>> {
    refuse(StatusCode::SERVICE_UNAVAILABLE, why)
}

fn refuse(status: StatusCode, why: &str) -> Result<Response<Bytes>> {
    answer(status, serde_json::to_vec(&json!({ "error": why }))?)
}

fn answer(status: StatusCode, body: Vec<u8>) -> Result<Response<Bytes>> {
    Ok(Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .header("cache-control", "no-store")
        .body(body.into())?)
}
