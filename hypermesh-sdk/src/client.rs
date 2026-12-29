// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The connection to the node running on this machine.

use std::path::PathBuf;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

use crate::api;
use crate::error::SdkError;

/// How long a call waits for its reply, unless told otherwise.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// How to reach the node.
#[derive(Debug, Clone)]
pub enum ConnectionMode {
    /// Through its Unix socket.
    Local {
        /// The socket. `None` looks where the `hypermesh` command does:
        /// `$HYPERMESH_SOCK`, `$XDG_RUNTIME_DIR/hypermesh/ctl.sock`,
        /// `~/.hypermesh/ctl.sock`, or else the machine's service at
        /// `/run/hypermesh/ctl.sock`.
        socket_path: Option<PathBuf>,
    },
}

/// A node, as a program on the same machine uses it.
///
/// Every call has a connection of its own, so calls can run side by side and a
/// late reply is never taken for the reply to another call.
#[derive(Debug, Clone)]
pub struct HyperMeshClient {
    socket: PathBuf,
    timeout: Duration,
}

#[derive(Serialize)]
struct RpcRequest<'a> {
    jsonrpc: &'static str,
    id: u64,
    method: &'a str,
    params: &'a Value,
}

#[derive(Deserialize)]
struct RpcResponse {
    #[serde(default)]
    result: Value,
    error: Option<RpcErrorObj>,
}

#[derive(Deserialize)]
struct RpcErrorObj {
    code: i64,
    message: String,
}

impl HyperMeshClient {
    /// A client for the node at the given socket, if one answers there.
    pub async fn connect(mode: ConnectionMode) -> Result<Self, SdkError> {
        let ConnectionMode::Local { socket_path } = mode;
        let client = Self {
            socket: socket_path.unwrap_or_else(default_socket),
            timeout: DEFAULT_TIMEOUT,
        };
        client.open().await?;
        Ok(client)
    }

    /// A client for this user's node.
    pub async fn connect_local() -> Result<Self, SdkError> {
        Self::connect(ConnectionMode::Local { socket_path: None }).await
    }

    /// Wait this long for a reply instead of 30 seconds: large assets take
    /// longer to store and to fetch.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Call any method of the node by name.
    pub async fn raw_call(&self, method: &str, params: Value) -> Result<Value, SdkError> {
        let reply = tokio::time::timeout(self.timeout, self.exchange(method, &params));
        let reply = reply.await.map_err(|_| SdkError::Timeout(self.timeout))??;
        match reply.error {
            Some(RpcErrorObj { code, message }) => Err(SdkError::Rpc { code, message }),
            None => Ok(reply.result),
        }
    }

    pub(crate) async fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        params: Value,
    ) -> Result<T, SdkError> {
        parse(self.raw_call(method, params).await?)
    }

    /// Call a method whose reply holds a list under `field`.
    pub(crate) async fn call_list<T: DeserializeOwned>(
        &self,
        method: &str,
        params: Value,
        field: &str,
    ) -> Result<Vec<T>, SdkError> {
        parse(self.raw_call(method, params).await?[field].take())
    }

    async fn open(&self) -> Result<UnixStream, SdkError> {
        let stream = UnixStream::connect(&self.socket).await;
        stream.map_err(|e| SdkError::Connection(format!("{}: {e}", self.socket.display())))
    }

    async fn exchange(&self, method: &str, params: &Value) -> Result<RpcResponse, SdkError> {
        let request = RpcRequest {
            jsonrpc: "2.0",
            id: 1,
            method,
            params,
        };
        let mut line = to_json(&request)?.to_string();
        line.push('\n');

        let (reader, mut writer) = self.open().await?.into_split();
        let lost = |e: std::io::Error| SdkError::Ipc(e.to_string());
        writer.write_all(line.as_bytes()).await.map_err(lost)?;
        let mut reply = String::new();
        let mut reader = BufReader::new(reader);
        if reader.read_line(&mut reply).await.map_err(lost)? == 0 {
            return Err(SdkError::Ipc("closed without a reply".into()));
        }
        serde_json::from_str(&reply).map_err(|e| SdkError::Serialization(e.to_string()))
    }

    /// The node itself.
    pub fn node(&self) -> api::node::NodeApi<'_> {
        api::node::NodeApi { client: self }
    }

    /// Types: what an asset is.
    pub fn catalog(&self) -> api::catalog::CatalogApi<'_> {
        api::catalog::CatalogApi { client: self }
    }

    /// Packages: publishing folders of files and installing them.
    pub fn package(&self) -> api::package::PackageApi<'_> {
        api::package::PackageApi { client: self }
    }

    /// Payments between nodes, and the prices they show.
    pub fn caesar(&self) -> api::caesar::CaesarApi<'_> {
        api::caesar::CaesarApi { client: self }
    }

    /// Assets: writing, reading and listing them.
    pub fn asset(&self) -> api::asset::AssetApi<'_> {
        api::asset::AssetApi { client: self }
    }

    /// Sharing private assets.
    pub fn share(&self) -> api::share::ShareApi<'_> {
        api::share::ShareApi { client: self }
    }

    /// The peers this node is connected to.
    pub fn network(&self) -> api::network::NetworkApi<'_> {
        api::network::NetworkApi { client: self }
    }

    /// Messages between nodes.
    pub fn message(&self) -> api::message::MessageApi<'_> {
        api::message::MessageApi { client: self }
    }

    /// The node's place in the matrix.
    pub fn topology(&self) -> api::topology::TopologyApi<'_> {
        api::topology::TopologyApi { client: self }
    }

    /// The node's own chain.
    pub fn blockchain(&self) -> api::blockchain::BlockchainApi<'_> {
        api::blockchain::BlockchainApi { client: self }
    }

    /// TLS certificates for assets.
    pub fn certificate(&self) -> api::certificate::CertificateApi<'_> {
        api::certificate::CertificateApi { client: self }
    }

    /// The names this node resolves.
    pub fn dns(&self) -> api::dns::DnsApi<'_> {
        api::dns::DnsApi { client: self }
    }

    /// The domains recorded on this node.
    pub fn domain(&self) -> api::domain::DomainApi<'_> {
        api::domain::DomainApi { client: self }
    }

    /// The dashboards deployed on this node.
    pub fn dashboard(&self) -> api::dashboard::DashboardApi<'_> {
        api::dashboard::DashboardApi { client: self }
    }

    /// The user's configuration file, as the node reads it.
    pub fn config(&self) -> api::config::ConfigApi<'_> {
        api::config::ConfigApi { client: self }
    }
}

pub(crate) fn to_json(value: &impl Serialize) -> Result<Value, SdkError> {
    serde_json::to_value(value).map_err(|e| SdkError::Serialization(e.to_string()))
}

pub(crate) fn parse<T: DeserializeOwned>(reply: Value) -> Result<T, SdkError> {
    serde_json::from_value(reply).map_err(|e| SdkError::Serialization(e.to_string()))
}

/// Where the node of `systemd/blockmatrix.service` answers.
const SERVICE_SOCKET: &str = "/run/hypermesh/ctl.sock";

fn default_socket() -> PathBuf {
    let dir = |name| std::env::var_os(name).map(PathBuf::from);
    if let Some(socket) = dir("HYPERMESH_SOCK") {
        return socket;
    }
    let folder = match dir("XDG_RUNTIME_DIR") {
        Some(runtime) => runtime.join("hypermesh"),
        None => dir("HOME")
            .unwrap_or_else(|| "/tmp".into())
            .join(".hypermesh"),
    };
    let (own, service) = (folder.join("ctl.sock"), PathBuf::from(SERVICE_SOCKET));
    if service.exists() && std::os::unix::net::UnixStream::connect(&own).is_err() {
        return service;
    }
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The calls themselves are checked against running nodes, by
    /// `tests/e2e/run.sh`.
    #[tokio::test]
    async fn without_a_node_the_error_names_the_socket() {
        let dir = tempfile::tempdir().expect("test: tempdir");
        let socket = dir.path().join("none.sock");
        let mode = ConnectionMode::Local {
            socket_path: Some(socket.clone()),
        };
        let error = HyperMeshClient::connect(mode)
            .await
            .expect_err("test: no node");
        assert!(matches!(&error, SdkError::Connection(_)));
        assert!(error.to_string().contains(&socket.display().to_string()));
    }
}
