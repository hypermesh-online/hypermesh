// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Unix domain socket server for the HyperMesh daemon.
//!
//! Listens on a Unix socket and dispatches JSON-RPC 2.0 requests
//! to the registered [`RequestHandler`].

use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::{
    self, protocol_versions_compatible, RpcRequest, RpcResponse, INVALID_PARAMS, INVALID_REQUEST,
    IPC_PROTOCOL_VERSION, PARSE_ERROR, PROTOCOL_VERSION_MISMATCH,
};
use anyhow::{Context, Result};
use nix::sys::stat::{umask, Mode};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::sync::{watch, Semaphore};

/// What anybody on this machine may take up, at a socket that is open to all.
const MOST_AT_ONCE: usize = 64;
const LONGEST_QUESTION: u64 = 64 * 1024;
const TIME_TO_ASK: Duration = Duration::from_secs(10);

/// IPC server that listens on a Unix domain socket.
#[derive(Debug)]
pub struct IpcServer {
    /// `None` if only the node's own user and root are let in.
    open_to_all: Option<Arc<Semaphore>>,
    socket_path: PathBuf,
    handler: Arc<RequestHandler>,
    shutdown_tx: watch::Sender<bool>,
    shutdown_rx: watch::Receiver<bool>,
}

impl IpcServer {
    /// Create a new server using the default socket path.
    pub fn new(handler: Arc<RequestHandler>) -> Result<Self> {
        Self::with_path(handler, protocol::socket_path())
    }

    /// One for every user of this machine, so `handler` must know only what anybody may ask.
    pub fn open_to_all(handler: Arc<RequestHandler>, socket_path: PathBuf) -> Result<Self> {
        let open_to_all = Some(Arc::new(Semaphore::new(MOST_AT_ONCE)));
        let server = Self::with_path(handler, socket_path)?;
        Ok(Self {
            open_to_all,
            ..server
        })
    }

    /// Create a server bound to a specific socket path.
    pub fn with_path(handler: Arc<RequestHandler>, socket_path: PathBuf) -> Result<Self> {
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        Ok(Self {
            open_to_all: None,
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
        let listener = match self.open_to_all {
            Some(_) => bind_for_all(path),
            None => UnixListener::bind(path),
        };
        let listener = listener.with_context(|| format!("cannot listen at {}", path.display()))?;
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
                            self.serve(stream);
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

    fn serve(&self, stream: tokio::net::UnixStream) {
        let handler = Arc::clone(&self.handler);
        let place = match self.open_to_all.clone().map(Semaphore::try_acquire_owned) {
            Some(Err(_)) => return tracing::debug!("too many ask at once"),
            Some(Ok(place)) => Some(place),
            None => None,
        };
        tokio::spawn(async move {
            let ended = match place {
                None => handle_connection(stream, handler, u64::MAX).await,
                Some(_place) => {
                    let asked = handle_connection(stream, handler, LONGEST_QUESTION);
                    let in_time = tokio::time::timeout(TIME_TO_ASK, asked).await;
                    in_time.unwrap_or_else(|_| Err(anyhow::anyhow!("it took too long")))
                }
            };
            if let Err(e) = ended {
                tracing::debug!(error = %e, "IPC connection ended");
            }
        });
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

/// The rights of a socket are what the process leaves to others of whatever it makes. What other
/// threads make meanwhile is in the data folder, which is closed as a whole. The right to enter it
/// must stay with the owner, or a folder made at that moment could never be used.
fn bind_for_all(path: &Path) -> std::io::Result<UnixListener> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _until_restored = ONE_AT_A_TIME.lock();
    let before = umask(Mode::from_bits_truncate(0o011));
    let listener = UnixListener::bind(path);
    umask(before);
    listener
}

/// Handle a single client connection: read lines, dispatch, write responses.
async fn handle_connection(
    stream: tokio::net::UnixStream,
    handler: Arc<RequestHandler>,
    longest: u64,
) -> Result<()> {
    let (reader, mut writer) = stream.into_split();
    let mut buf_reader = BufReader::new(reader);
    let mut line = String::new();

    loop {
        line.clear();
        let mut question = (&mut buf_reader).take(longest);
        let bytes_read = question
            .read_line(&mut line)
            .await
            .context("failed to read from IPC client")?;
        anyhow::ensure!((bytes_read as u64) < longest, "the question is too long");

        if bytes_read == 0 {
            tracing::debug!("IPC client disconnected");
            break;
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let (response, file) = match serde_json::from_str::<RpcRequest>(trimmed) {
            Ok(request) => match refused(&request, &handler) {
                Some(refusal) if request.bytes.is_some() => {
                    // Its file would be taken for the next request.
                    write(&mut writer, &refusal, &[]).await?;
                    break;
                }
                Some(refusal) => (refusal, Vec::new()),
                None => {
                    let file = read_file(&mut buf_reader, request.bytes.unwrap_or(0)).await?;
                    handler.carry(request, file).await
                }
            },
            Err(e) => {
                let code = if e.is_data() {
                    INVALID_REQUEST
                } else {
                    PARSE_ERROR
                };
                let nobodys = serde_json::Value::Null;
                let said = format!("not a request: {e}");
                (RpcResponse::error(nobodys, code, said), Vec::new())
            }
        };
        write(&mut writer, &response, &file).await?;
    }

    Ok(())
}

/// Phase J.1 — gate on major-version compatibility. Old clients without `protocol_version` are
/// accepted (forward-compat with pre-J.1 nodes); new clients with a mismatched major version are
/// rejected with a helpful upgrade hint. So is a file that the method has no use for.
fn refused(request: &RpcRequest, handler: &RequestHandler) -> Option<RpcResponse> {
    let theirs = request.protocol_version.as_deref();
    if let Some(theirs) = theirs.filter(|v| !protocol_versions_compatible(v, IPC_PROTOCOL_VERSION))
    {
        let said = format!(
            "incompatible CLI protocol version: client {theirs} vs daemon {IPC_PROTOCOL_VERSION} \
             (major versions differ; run `hypermesh update` to upgrade the client)"
        );
        let code = PROTOCOL_VERSION_MISMATCH;
        return Some(RpcResponse::error(request.id.clone(), code, said));
    }
    if request.bytes.is_some() && !handler.takes_bytes(&request.method) {
        let said = format!("{} takes no file", request.method);
        return Some(RpcResponse::error(request.id.clone(), INVALID_PARAMS, said));
    }
    None
}

async fn read_file(from: &mut (impl AsyncReadExt + Unpin), size: u64) -> Result<Vec<u8>> {
    let mut file = Vec::new();
    from.take(size).read_to_end(&mut file).await?;
    anyhow::ensure!(file.len() as u64 == size, "the file ended too soon");
    Ok(file)
}

async fn write(
    to: &mut (impl AsyncWriteExt + Unpin),
    response: &RpcResponse,
    file: &[u8],
) -> Result<()> {
    let mut line = serde_json::to_vec(response).context("failed to serialize response")?;
    line.push(b'\n');
    for part in [&line, file] {
        to.write_all(part)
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

    #[test]
    fn a_folder_made_while_a_socket_is_opened_can_be_used() {
        let tmp = TempDir::new().expect("test: tempdir");
        let runtime = tokio::runtime::Runtime::new().expect("test: runtime");
        let _inside = runtime.enter();
        std::thread::scope(|threads| {
            let opened = threads.spawn(|| {
                let _inside = runtime.enter();
                for n in 0..2000 {
                    let path = tmp.path().join(format!("{n}.sock"));
                    drop(bind_for_all(&path).expect("test: bind"));
                }
            });
            for n in 0.. {
                if opened.is_finished() {
                    break;
                }
                let folder = tmp.path().join(format!("folder-{n}"));
                std::fs::create_dir(&folder).expect("test: folder");
                std::fs::write(folder.join("file"), "x").expect("test: file in it");
            }
        });
    }

    #[tokio::test]
    async fn one_open_to_all_answers_its_own_questions_only() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDir::new().expect("test: tempdir");
        let sock = test_socket_path(&tmp);
        let mut handler = RequestHandler::new();
        for method in ["ping", "shutdown"] {
            let done = |_| Box::pin(async { Ok(serde_json::json!("done")) }) as _;
            handler.register(method, Arc::new(done));
        }
        let handler = Arc::new(handler.only(&["ping"]));
        let server = IpcServer::open_to_all(handler, sock.clone()).expect("test: create server");
        let listener = server.listen().expect("test: listen");
        let mode = std::fs::metadata(&sock)
            .expect("test: socket")
            .permissions();
        assert_eq!(mode.mode() & 0o777, 0o766);
        tokio::spawn(async move { server.answer(listener).await });

        let client = IpcClient::with_path(sock);
        let asked = client.call("ping", serde_json::json!({})).await;
        assert!(asked.expect("test: an answer").error.is_none());
        let asked = client.call("shutdown", serde_json::json!({})).await;
        assert!(asked.expect("test: an answer").error.is_some());
        let long = "x".repeat(LONGEST_QUESTION as usize);
        assert!(client.call("ping", long.into()).await.is_err());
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
