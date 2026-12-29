// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! IPC client for connecting to the HyperMesh daemon.
//!
//! Sends JSON-RPC 2.0 requests over a Unix domain socket and reads responses.

use crate::ipc::protocol::{self, RpcRequest, RpcResponse};
use anyhow::{Context, Result};
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

/// How long to wait for the answer to a call.
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// The same for a call that moves an asset, which takes as long as the network needs.
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(60 * 60);

fn patience(method: &str) -> Duration {
    match method {
        "store" | "fetch" | "asset.write" | "asset.read" => TRANSFER_TIMEOUT,
        _ => CALL_TIMEOUT,
    }
}

/// Client for communicating with the HyperMesh daemon over IPC.
#[derive(Debug, Clone)]
pub struct IpcClient {
    socket_path: PathBuf,
}

impl IpcClient {
    /// Create a client for the node that runs here: the user's own, or else the machine's service.
    pub fn new() -> Self {
        Self {
            socket_path: protocol::client_socket_path(),
        }
    }

    /// Create a client targeting a specific socket path (for testing).
    pub fn with_path(socket_path: PathBuf) -> Self {
        Self { socket_path }
    }

    /// Where the daemon is looked for.
    pub fn socket_path(&self) -> &std::path::Path {
        &self.socket_path
    }

    /// Quick check: does the socket file exist on disk?
    pub fn daemon_running(&self) -> bool {
        self.socket_path.exists()
    }

    /// Check if the daemon is actually responding (socket exists AND answers ping).
    pub async fn is_daemon_running(&self) -> bool {
        if !self.socket_path.exists() {
            return false;
        }
        // Attempt a connection — if it fails, daemon is not running
        UnixStream::connect(&self.socket_path).await.is_ok()
    }

    /// Whether a node is there, but not for this user.
    pub async fn is_closed_to_us(&self) -> bool {
        let refused = UnixStream::connect(&self.socket_path).await.err();
        refused.is_some_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
    }

    /// Send an RPC request and wait for the response: up to 30 s, or an hour if it moves an asset.
    pub async fn call(&self, method: &str, params: serde_json::Value) -> Result<RpcResponse> {
        let request = RpcRequest::new(method, params);
        let mut request_bytes =
            serde_json::to_vec(&request).context("failed to serialize request")?;
        request_bytes.push(b'\n');

        let limit = patience(method);
        let result = tokio::time::timeout(limit, async {
            let stream = UnixStream::connect(&self.socket_path)
                .await
                .context("failed to connect to daemon socket")?;

            let (reader, mut writer) = stream.into_split();
            writer
                .write_all(&request_bytes)
                .await
                .context("failed to write request")?;

            let mut buf_reader = BufReader::new(reader);
            let mut line = String::new();
            buf_reader
                .read_line(&mut line)
                .await
                .context("failed to read response")?;

            let response: RpcResponse =
                serde_json::from_str(line.trim()).context("failed to parse response")?;
            Ok(response)
        })
        .await;

        match result {
            Ok(inner) => inner,
            Err(_elapsed) => anyhow::bail!("RPC call timed out after {}s", limit.as_secs()),
        }
    }

    /// Send an RPC request and extract the result value, returning an error
    /// if the response contains an RPC error.
    pub async fn call_ok(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value> {
        let response = self.call(method, params).await?;
        if let Some(err) = response.error {
            anyhow::bail!("RPC error {}: {} (code {})", method, err.message, err.code);
        }
        response
            .result
            .ok_or_else(|| anyhow::anyhow!("RPC response missing both result and error"))
    }
}

impl Default for IpcClient {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_daemon_not_running() {
        let client = IpcClient::with_path(PathBuf::from("/tmp/nonexistent-hypermesh.sock"));
        assert!(!client.daemon_running());
        assert!(!client.is_daemon_running().await);
    }

    #[tokio::test]
    async fn test_call_fails_when_no_daemon() {
        let client = IpcClient::with_path(PathBuf::from("/tmp/nonexistent-hypermesh.sock"));
        let result = client.call("ping", serde_json::json!(null)).await;
        assert!(result.is_err());
    }
}
