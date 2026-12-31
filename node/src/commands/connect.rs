// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Connect/disconnect subcommand handler -- starts the node daemon.

use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use tokio::sync::watch;
use tracing::{error, info, warn};

use blockmatrix::bootstrap::{self as paths, NodeBootstrap, PrivacyMode};
use blockmatrix::certificates::CertificateDesk;
use blockmatrix::dns::local_names::LocalNames;
use blockmatrix::identity::FalconIdentity;
use blockmatrix::intelligence::ngauge_bridge::NGaugeBridge;
use blockmatrix::ipc::{self, DaemonState, IpcServer};
use blockmatrix::matrix::coordinate::MatrixCoordinate;
use blockmatrix::messaging::store::MessageStore;
use blockmatrix::payments::PaymentDesk;
use blockmatrix::sharing::inbox::InboxStore;

use crate::cli::Cli;
use crate::local_node::LocalNode;

use super::node_bringup::{start_network, NetworkStartInput, NetworkStartResult};
use super::services::register_default_dashboard;
use super::tell::tell;

/// What the node and its peers both work on. The network brings something in, and the commands
/// read the same store.
struct Desks {
    inbox: Arc<InboxStore>,
    messages: Arc<MessageStore>,
    certificates: Option<Arc<CertificateDesk>>,
    payments: Option<Arc<PaymentDesk>>,
}

impl Desks {
    async fn open(cli: &Cli, node: &LocalNode) -> Result<Self> {
        let folder = node.data_dir.join(&node.id);
        let inbox = InboxStore::new(Some(folder.join("inbox")));
        let messages = MessageStore::new(Some(folder.join("messages")));
        // Both write their whole file on every change, so what is there must be
        // read before anything arrives.
        inbox.load().await;
        messages.load().await;
        Ok(Self {
            inbox: Arc::new(inbox),
            messages: Arc::new(messages),
            certificates: open_certificates(cli, &node.data_dir, &node.boot).await,
            payments: open_payments(cli, &node.data_dir, &node.boot).await,
        })
    }
}

/// The authority for this node's assets. Without it the node still does all
/// else, so a damaged log does not keep it from starting.
async fn open_certificates(
    cli: &Cli,
    data_dir: &Path,
    bootstrap: &NodeBootstrap,
) -> Option<Arc<CertificateDesk>> {
    let open = async {
        let identity = FalconIdentity::load_or_create(&paths::identity_dir(data_dir))?;
        let chain = bootstrap.blockchain().clone();
        CertificateDesk::open(data_dir, &cli.network_id, chain, Arc::new(identity)).await
    };
    match open.await {
        Ok(desk) => Some(Arc::new(desk)),
        Err(e) => {
            error!("This node issues and checks no certificates: {e:#}");
            None
        }
    }
}

/// The desk for payments. The node does all else without it.
async fn open_payments(
    cli: &Cli,
    data_dir: &Path,
    bootstrap: &NodeBootstrap,
) -> Option<Arc<PaymentDesk>> {
    let open = async {
        let config = crate::config::load_config(cli)?.payments;
        let identity = FalconIdentity::load_or_create(&paths::identity_dir(data_dir))?;
        let chain = bootstrap.blockchain().clone();
        let desk = PaymentDesk::open(config, &cli.network_id, chain, Arc::new(identity)).await?;
        anyhow::Ok(desk.through(cli.teller.clone()))
    };
    match open.await {
        Ok(desk) => Some(Arc::new(desk)),
        Err(e) => {
            error!("This node takes no payments: {e:#}");
            None
        }
    }
}

/// Run the node: its network, the commands' socket, and all that goes on in the background, until
/// it is told to stop.
pub(crate) async fn run_connect(cli: &Cli, node: LocalNode) -> Result<()> {
    info!("Starting node services...");
    let local = node.state(cli)?;
    let mode = cli.privacy.into();
    if node.boot.privacy_mode().await != mode {
        node.boot.set_privacy_mode(mode).await?;
    }
    let desks = Desks::open(cli, &node).await?;
    let network = join_network(cli, &node, &desks, &local).await?;
    let (shutdown, asked) = watch::channel(false);
    let state = daemon_state(cli, &node, desks, network, local, shutdown).await?;
    index_receipts(&state).await;
    // With or without a network, a lent key goes when it expires.
    let key_desk = state.key_desk();
    tokio::spawn(async move { key_desk.expire_keys().await });

    let (boot, data_dir, id) = (&node.boot, node.data_dir.as_path(), node.id.as_str());
    register_default_dashboard(boot, data_dir, id, node.coord).await;
    if let Some(name) = &cli.name {
        if let Err(e) = register_node_dns_name(name, boot, data_dir, id, node.coord).await {
            warn!("DNS self-registration failed for '{name}': {e}");
        }
    }
    // Only now, so that the first command already finds what the node writes about itself.
    let server = serve_commands(cli, &state)?;
    crate::confine::once_it_listens(cli);
    info!("Node running in {:?} mode", boot.privacy_mode().await);
    tell(&state);
    told_to_stop(asked).await;
    stop(&node, &state, &server).await;
    Ok(())
}

/// Start the network. A private node that names no peers has none.
async fn join_network(
    cli: &Cli,
    node: &LocalNode,
    desks: &Desks,
    local: &DaemonState,
) -> Result<Option<NetworkStartResult>> {
    let (privacy_mode, has_peers) = (node.boot.privacy_mode().await, !cli.bootstrap.is_empty());
    if privacy_mode == PrivacyMode::PRIVATE && !has_peers {
        return Ok(None);
    }
    let input = NetworkStartInput {
        cli,
        coord: node.coord,
        nid: &node.id,
        data_dir: &node.data_dir,
        bootstrap: &node.boot,
        privacy_mode,
        has_bootstrap_peers: has_peers,
        shard_store: local.shard_store.clone(),
        share_inbox_store: desks.inbox.clone(),
        message_store: desks.messages.clone(),
        certificates: desks.certificates.clone(),
        payments: desks.payments.clone(),
        // No federation is wired yet, so the loop that looks for its members stays off.
        federation_manager: None,
    };
    Ok(Some(start_network(input).await?))
}

/// What the commands work on: the node, its desks, and its network if it has one.
async fn daemon_state(
    cli: &Cli,
    node: &LocalNode,
    desks: Desks,
    network: Option<NetworkStartResult>,
    local: DaemonState,
    shutdown_tx: watch::Sender<bool>,
) -> Result<Arc<DaemonState>> {
    let packages = crate::config::load_config(cli)?.packages;
    // A node from before Catalog gets its system types here.
    let proof = crate::hardware::build_hardware_state_proof(&node.id, node.coord);
    let types = crate::types::open(node.boot.blockchain(), &proof, packages).await?;
    let mut state = DaemonState {
        privacy_mode: node.boot.privacy_mode().await,
        shutdown_tx,
        catalog_registry: Some(catalog::wire_catalog_registry(types)),
        inbox_store: Some(desks.inbox),
        message_store: Some(desks.messages),
        certificates: desks.certificates,
        payments: desks.payments,
        ..local
    };
    if let Some(started) = network {
        state.network = Some(started.network);
        state.shard_transport = Some(started.shard_transport);
        state.shard_location_index = Some(started.shard_location_index);
        state.consumer_provider_manager = Some(started.consumer_provider_manager);
        state.ngauge_bridge = Some(Arc::new(NGaugeBridge::new(
            started.swarm_demand_tracker,
            started.ngauge_analytics,
            hypermesh_lib::NetworkId::from_wire_str(&cli.network_id),
        )));
    }
    Ok(Arc::new(state))
}

/// Receipts written before a restart can be looked up after it (`chain.lookup_cross_receipt`).
async fn index_receipts(state: &DaemonState) {
    let receipts = &state.receipt_validator;
    let count = receipts.rebuild_from_chain(&state.blockchain).await;
    if count > 0 {
        info!("CrossChainReceiptValidator: indexed {count} receipt(s) from persisted chain");
    }
}

/// Answer commands on the node's socket. Without it nobody could ask the node anything, or stop it.
/// The second one, if it is asked for, is for a gateway.
fn serve_commands(cli: &Cli, state: &Arc<DaemonState>) -> Result<Vec<Arc<IpcServer>>> {
    let handler = || {
        let mut handler = ipc::RequestHandler::new();
        ipc::register_all(&mut handler, state.clone());
        handler
    };
    let mut servers = vec![IpcServer::new(Arc::new(handler()))?];
    if let Some(path) = &cli.public_socket {
        let public = Arc::new(handler().only(&ipc::handlers::PUBLIC));
        servers.push(IpcServer::open_to_all(public, path.clone())?);
    }
    let servers: Vec<_> = servers.into_iter().map(Arc::new).collect();
    for server in &servers {
        let (running, listener) = (server.clone(), server.listen()?);
        tokio::spawn(async move { running.answer(listener).await });
    }
    Ok(servers)
}

/// Returns on Ctrl+C, on SIGTERM, or when a command asks for it.
async fn told_to_stop(mut asked: watch::Receiver<bool>) {
    tokio::select! {
        result = tokio::signal::ctrl_c() => {
            if let Err(e) = result {
                warn!("Failed to listen for Ctrl+C: {e}");
            }
            info!("Ctrl+C received, shutting down...");
        }
        () = terminated() => info!("SIGTERM received, shutting down..."),
        _ = asked.changed() => info!("Shutdown requested via IPC"),
    }
}

#[cfg(unix)]
async fn terminated() {
    use tokio::signal::unix::{signal, SignalKind};
    match signal(SignalKind::terminate()) {
        Ok(mut signal) => {
            signal.recv().await;
        }
        Err(e) => {
            warn!("Failed to install SIGTERM handler: {e}");
            std::future::pending().await
        }
    }
}

#[cfg(not(unix))]
async fn terminated() {
    std::future::pending().await
}

async fn stop(node: &LocalNode, state: &DaemonState, servers: &[Arc<IpcServer>]) {
    // Close the STOQ transport FIRST so the accept loop + every per-peer
    // message loop unpark from quinn and return, dropping their connections
    // and the driver. Without this, a node with active peers hangs until the
    // QUIC idle-timeout (~30s) instead of exiting promptly.
    if let Some(network) = state.network.as_ref() {
        network.shutdown().await;
    }
    servers.iter().for_each(|server| server.shutdown());
    info!("Shutting down -- flushing persistence...");
    if let Err(e) = node.persistence.flush().await {
        warn!("Persistence flush error: {e}");
    }
    if let Err(e) = node.persistence.shutdown().await {
        warn!("Persistence shutdown error: {e}");
    }
    info!("Persistence flushed, shutdown complete.");
}

/// Register a DNS name for this node on the local blockchain.
///
/// This replicates the `dns register` command logic so that nodes can
/// self-register their name at boot via `--name`.
async fn register_node_dns_name(
    name: &str,
    bootstrap: &NodeBootstrap,
    data_dir: &Path,
    node_id: &str,
    coord: MatrixCoordinate,
) -> Result<()> {
    // TODO: Use the node's peer-facing address once NAT detection is implemented.
    // For now, register with ::1 -- peers discover the real address from the
    // STOQ connection's remote address, not from the DNS record's stored IP.
    let target_addr = std::net::IpAddr::from(std::net::Ipv6Addr::LOCALHOST);

    let state_proof = crate::hardware::build_hardware_state_proof(node_id, coord);
    let block = LocalNames::new(bootstrap.dns(), data_dir, node_id)
        .register(
            &bootstrap.blockchain(),
            &state_proof,
            name,
            target_addr,
            None,
        )
        .await?;

    info!(
        "DNS self-registered '{}' -> {} (block #{})",
        name, target_addr, block.index,
    );

    Ok(())
}
