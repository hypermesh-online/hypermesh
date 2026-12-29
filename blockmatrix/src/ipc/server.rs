// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Unix domain socket server for the HyperMesh daemon.
//!
//! Listens on a Unix socket and dispatches JSON-RPC 2.0 requests
//! to the registered [`RequestHandler`].

use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::{
    self, protocol_versions_compatible, RpcRequest, RpcResponse, INTERNAL_ERROR,
    IPC_PROTOCOL_VERSION, PROTOCOL_VERSION_MISMATCH,
};
use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::sync::watch;

/// IPC server that listens on a Unix domain socket.
#[derive(Debug)]
pub struct IpcServer {
    socket_path: PathBuf,
    handler: Arc<RequestHandler>,
    shutdown_tx: watch::Sender<bool>,
    shutdown_rx: watch::Receiver<bool>,
}

impl IpcServer {
    /// Create a new server using the default socket path.
    pub fn new(handler: Arc<RequestHandler>) -> Result<Self> {
        let socket_path = protocol::socket_path();
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        Ok(Self {
            socket_path,
            handler,
            shutdown_tx,
            shutdown_rx,
        })
    }

    /// Create a server bound to a specific socket path (for testing).
    pub fn with_path(handler: Arc<RequestHandler>, socket_path: PathBuf) -> Result<Self> {
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        Ok(Self {
            socket_path,
            handler,
            shutdown_tx,
            shutdown_rx,
        })
    }

    /// Listen, and answer until shutdown is signalled.
    pub async fn run(&self) -> Result<()> {
        self.answer(self.listen()?).await;
        Ok(())
    }

    /// Open the socket. An error if somebody else answers there.
    pub fn listen(&self) -> Result<UnixListener> {
        let path = &self.socket_path;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).context("failed to create socket directory")?;
        }
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            anyhow::bail!("another node answers at {} already", path.display());
        }
        // One that was killed leaves its socket behind.
        let _ = std::fs::remove_file(path);
        let listener = UnixListener::bind(path)
            .with_context(|| format!("cannot listen at {}", path.display()))?;
        tracing::info!(path = %path.display(), "IPC server listening");
        Ok(listener)
    }

    /// Answer who asks at `listener`, until shutdown is signalled.
    pub async fn answer(&self, listener: UnixListener) {
        let mut shutdown_rx = self.shutdown_rx.clone();

        loop {
            tokio::select! {
                accept_result = listener.accept() => {
                    match accept_result {
                        Ok((stream, _addr)) => {
                            tracing::debug!("IPC client connected");
                            let handler = Arc::clone(&self.handler);
                            tokio::spawn(async move {
                                if let Err(e) = handle_connection(stream, handler).await {
                                    tracing::debug!(error = %e, "IPC connection ended");
                                }
                            });
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "failed to accept IPC connection");
                        }
                    }
                }
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        tracing::info!("IPC server shutting down");
                        break;
                    }
                }
            }
        }

        let _ = std::fs::remove_file(&self.socket_path);
    }

    /// Signal the server to shut down.
    pub fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    /// Path where the server socket is bound.
    pub fn socket_path(&self) -> &PathBuf {
        &self.socket_path
    }
}

/// Handle a single client connection: read lines, dispatch, write responses.
async fn handle_connection(
    stream: tokio::net::UnixStream,
    handler: Arc<RequestHandler>,
) -> Result<()> {
    let (reader, mut writer) = stream.into_split();
    let mut buf_reader = BufReader::new(reader);
    let mut line = String::new();

    loop {
        line.clear();
        let bytes_read = buf_reader
            .read_line(&mut line)
            .await
            .context("failed to read from IPC client")?;

        if bytes_read == 0 {
            tracing::debug!("IPC client disconnected");
            break;
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let response = match serde_json::from_str::<RpcRequest>(trimmed) {
            Ok(request) => {
                // Phase J.1 — gate on major-version compatibility. Old
                // clients without `protocol_version` are accepted
                // (forward-compat with pre-J.1 nodes); new clients with
                // a mismatched major version are rejected with a
                // helpful upgrade hint.
                if let Some(ref client_v) = request.protocol_version {
                    if !protocol_versions_compatible(client_v, IPC_PROTOCOL_VERSION) {
                        let msg = format!(
                            "incompatible CLI protocol version: client {} vs daemon {} (major \
                             versions differ; run `hypermesh update` to upgrade the client)",
                            client_v, IPC_PROTOCOL_VERSION
                        );
                        RpcResponse::error(request.id, PROTOCOL_VERSION_MISMATCH, msg)
                    } else {
                        handler.dispatch(request).await
                    }
                } else {
                    handler.dispatch(request).await
                }
            }
            Err(e) => RpcResponse::error(0, INTERNAL_ERROR, format!("parse error: {e}")),
        };

        let mut response_bytes =
            serde_json::to_vec(&response).context("failed to serialize response")?;
        response_bytes.push(b'\n');
        writer
            .write_all(&response_bytes)
            .await
            .context("failed to write response")?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::client::IpcClient;
    use std::sync::Arc;
    use tempfile::TempDir;

    fn test_socket_path(dir: &TempDir) -> PathBuf {
        dir.path().join("test.sock")
    }

    fn make_ping_handler() -> Arc<RequestHandler> {
        let mut handler = RequestHandler::new();
        handler.register(
            "ping",
            Arc::new(|_params| Box::pin(async { Ok(serde_json::json!("pong")) })),
        );
        Arc::new(handler)
    }

    /// Wait for a socket file to appear and be connectable, with timeout.
    async fn wait_for_socket(path: &PathBuf) {
        for _ in 0..200 {
            if path.exists() {
                // Socket file exists — try connecting to confirm listener is ready
                for _ in 0..20 {
                    if tokio::net::UnixStream::connect(path).await.is_ok() {
                        return;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(
            path.exists(),
            "test: socket did not appear within timeout: {}",
            path.display()
        );
    }

    #[tokio::test]
    async fn test_server_client_round_trip() {
        let tmp = TempDir::new().expect("test: tempdir");
        let sock = test_socket_path(&tmp);

        let handler = make_ping_handler();
        let server =
            Arc::new(IpcServer::with_path(handler, sock.clone()).expect("test: create server"));

        let server_clone = Arc::clone(&server);
        let server_handle = tokio::spawn(async move {
            let _ = server_clone.run().await;
        });

        wait_for_socket(&sock).await;

        let client = IpcClient::with_path(sock.clone());
        let resp = client
            .call("ping", serde_json::json!(null))
            .await
            .expect("test: call ping");
        assert!(resp.error.is_none());
        assert_eq!(
            resp.result.expect("test: result"),
            serde_json::json!("pong")
        );

        server.shutdown();
        let _ = server_handle.await;
    }

    #[tokio::test]
    async fn test_server_shutdown_cleans_socket() {
        let tmp = TempDir::new().expect("test: tempdir");
        let sock = test_socket_path(&tmp);

        let handler = make_ping_handler();
        let server =
            Arc::new(IpcServer::with_path(handler, sock.clone()).expect("test: create server"));

        let server_clone = Arc::clone(&server);
        let run_handle = tokio::spawn(async move {
            let _ = server_clone.run().await;
        });

        wait_for_socket(&sock).await;
        assert!(sock.exists(), "test: socket should exist while running");

        server.shutdown();
        let _ = run_handle.await;

        assert!(
            !sock.exists(),
            "test: socket should be removed after shutdown"
        );
    }

    #[tokio::test]
    async fn a_dead_nodes_socket_is_taken_over_and_a_living_ones_is_not() {
        let tmp = TempDir::new().expect("test: tempdir");
        let sock = test_socket_path(&tmp);
        // What a killed node leaves behind, in a folder where another one lives.
        drop(std::os::unix::net::UnixListener::bind(&sock).expect("test: bind"));
        std::fs::write(
            tmp.path().join("daemon.pid"),
            std::process::id().to_string(),
        )
        .expect("test: pid");
        let server = || IpcServer::with_path(make_ping_handler(), sock.clone());
        let first = server().expect("test: create server");
        let _listener = first.listen().expect("test: the dead node's socket");
        let second = server().expect("test: create server").listen();
        assert!(second.is_err_and(|e| e.to_string().contains("another node")));
    }

    #[tokio::test]
    async fn test_client_error_when_no_daemon() {
        let tmp = TempDir::new().expect("test: tempdir");
        let sock = tmp.path().join("nonexistent.sock");

        let client = IpcClient::with_path(sock);
        let result = client.call("ping", serde_json::json!(null)).await;
        assert!(result.is_err(), "test: should fail when no daemon running");
    }
}
