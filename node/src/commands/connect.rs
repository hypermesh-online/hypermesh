// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Connect/disconnect subcommand handler -- starts the node daemon.

use anyhow::Result;
use tracing::{error, info, warn};

use blockmatrix::bootstrap::{NodeBootstrap, PrivacyMode};
use blockmatrix::certificates::CertificateDesk;
use blockmatrix::dns::local_names::LocalNames;
use blockmatrix::ipc;
use blockmatrix::matrix::coordinate::MatrixCoordinate;
use blockmatrix::network::shard_store::ShardStore;
use blockmatrix::network::shard_transport::StoqShardTransport;
use blockmatrix::network::NetworkManager;
use blockmatrix::payments::PaymentDesk;
use blockmatrix::persistence::PersistenceManager;

use crate::cli::Cli;

use super::node_transport::open_shard_store;
use super::services::register_default_dashboard;

/// Call a service method via IPC and print the result.
pub async fn service_ipc_call(
    method: &str,
    params: serde_json::Value,
    json_output: bool,
) -> Result<()> {
    let client = ipc::IpcClient::new();
    if !client.is_daemon_running().await {
        if json_output {
            let err = serde_json::json!({
                "error": "daemon_offline",
                "message": format!("Service method '{}' requires a running daemon", method),
                "hint": "Start with: hypermesh connect public",
            });
            println!("{}", serde_json::to_string_pretty(&err).unwrap_or_default());
        } else {
            eprintln!(
                "Service '{}' requires a running daemon.\nStart with: hypermesh connect public",
                method.split('.').next().unwrap_or(method),
            );
        }
        std::process::exit(1);
    }
    match client.call_ok(method, params).await {
        Ok(resp) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&resp).unwrap_or_default()
            );
        }
        Err(e) => {
            if json_output {
                let err = serde_json::json!({
                    "error": "service_error",
                    "method": method,
                    "message": format!("{e}"),
                });
                println!("{}", serde_json::to_string_pretty(&err).unwrap_or_default());
            } else {
                eprintln!("Error calling {method}: {e}");
            }
            std::process::exit(1);
        }
    }
    Ok(())
}

/// The authority for this node's assets. Without it the node still does all
/// else, so a damaged log does not keep it from starting.
fn open_certificates(
    cli: &Cli,
    data_dir: &std::path::Path,
    bootstrap: &NodeBootstrap,
) -> Option<std::sync::Arc<CertificateDesk>> {
    let identity_dir = blockmatrix::bootstrap::identity_dir(data_dir);
    let opened = blockmatrix::identity::FalconIdentity::load_or_create(&identity_dir)
        .and_then(|identity| {
            let chain = bootstrap.blockchain().clone();
            CertificateDesk::open(
                data_dir,
                &cli.network_id,
                chain,
                std::sync::Arc::new(identity),
            )
        })
        .map(std::sync::Arc::new);
    match opened {
        Ok(desk) => Some(desk),
        Err(e) => {
            error!("This node issues and checks no certificates: {e:#}");
            None
        }
    }
}

/// The desk for payments. The node does all else without it.
async fn open_payments(
    cli: &Cli,
    data_dir: &std::path::Path,
    bootstrap: &NodeBootstrap,
) -> Option<std::sync::Arc<PaymentDesk>> {
    let open = async {
        let config = crate::config::load_config(cli)?.payments;
        let identity_dir = blockmatrix::bootstrap::identity_dir(data_dir);
        let identity = blockmatrix::identity::FalconIdentity::load_or_create(&identity_dir)?;
        let chain = bootstrap.blockchain().clone();
        PaymentDesk::open(
            config,
            &cli.network_id,
            chain,
            std::sync::Arc::new(identity),
        )
        .await
    };
    match open.await {
        Ok(desk) => Some(std::sync::Arc::new(desk)),
        Err(e) => {
            error!("This node takes no payments: {e:#}");
            None
        }
    }
}

/// Run the connect/start flow: initialize STOQ, network, sync loops, IPC server,
/// then wait for Ctrl+C or IPC shutdown.
pub async fn run_connect(
    cli: &Cli,
    coord: MatrixCoordinate,
    nid: &str,
    data_dir: &std::path::Path,
    bootstrap: &NodeBootstrap,
    persistence: std::sync::Arc<PersistenceManager>,
) -> Result<()> {
    info!("Starting node services...");

    let target_mode = cli.privacy.into();
    if bootstrap.privacy_mode().await != target_mode {
        bootstrap.set_privacy_mode(target_mode).await?;
    }

    let mut network_ref: Option<std::sync::Arc<NetworkManager>> = None;
    let mut shard_store_ref: Option<std::sync::Arc<ShardStore>> = None;
    let mut shard_transport_ref: Option<std::sync::Arc<StoqShardTransport>> = None;
    let mut shard_location_index_ref: Option<
        std::sync::Arc<blockmatrix::network::swarm_provider::ShardLocationIndex>,
    > = None;
    let mut consumer_provider_manager_ref: Option<
        std::sync::Arc<blockmatrix::network::consumer_provider::ConsumerProviderManager>,
    > = None;
    let mut ngauge_bits: Option<NGaugeBits> = None;

    let privacy_mode = bootstrap.privacy_mode().await;
    let has_bootstrap_peers = !cli.bootstrap.is_empty();

    // P3 (F5): a single shared InboxStore for received share invitations. The
    // SAME Arc is handed to the network `PeerContext` (so TAG_SHARE_INVITE
    // deliveries land here) and to the daemon state (so `share.inbox` /
    // `share.accept` read the same store).
    let share_inbox_store = std::sync::Arc::new(blockmatrix::sharing::inbox::InboxStore::new(
        Some(data_dir.join(nid).join("inbox")),
    ));
    let message_store = std::sync::Arc::new(blockmatrix::messaging::store::MessageStore::new(
        Some(data_dir.join(nid).join("messages")),
    ));
    // Both write their whole file on every change, so what is there must be
    // read before anything arrives.
    share_inbox_store.load().await?;
    message_store.load().await?;
    let certificates = open_certificates(cli, data_dir, bootstrap);
    let payments = open_payments(cli, data_dir, bootstrap).await;

    if privacy_mode != PrivacyMode::PRIVATE || has_bootstrap_peers {
        let result = super::node_bringup::start_network(
            cli,
            coord,
            nid,
            data_dir,
            bootstrap,
            privacy_mode,
            has_bootstrap_peers,
            share_inbox_store.clone(),
            message_store.clone(),
            certificates.clone(),
            payments.clone(),
            // Alpha default: no federation CA wired yet (self-signing only),
            // matching `DaemonState.federation_manager: None` below. The
            // CA-discovery loop stays inert until federation opt-in.
            None,
        )
        .await?;
        network_ref = Some(result.network);
        shard_store_ref = Some(result.shard_store);
        shard_transport_ref = Some(result.shard_transport);
        shard_location_index_ref = Some(result.shard_location_index);
        consumer_provider_manager_ref = Some(result.consumer_provider_manager);
        {
            ngauge_bits = Some(NGaugeBits {
                demand_tracker: result.swarm_demand_tracker,
                analytics: result.ngauge_analytics,
            });
        }
    }

    // --- IPC Server Setup ---
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::watch::channel(false);

    let daemon_shard_store = match shard_store_ref {
        Some(store) => store,
        None => open_shard_store(cli, &data_dir, nid)?,
    };

    let packages = crate::config::load_config(cli)?.packages;
    // A node from before Catalog gets its system types here.
    let proof = crate::hardware::build_hardware_state_proof(nid, coord);
    let types = crate::types::open(bootstrap.blockchain(), &proof, packages).await?;

    let daemon_state = std::sync::Arc::new(ipc::DaemonState {
        blockchain: bootstrap.blockchain().clone(),
        persistence: persistence.clone(),
        network: network_ref,
        shard_store: daemon_shard_store,
        shard_transport: shard_transport_ref,
        coordinate: coord,
        node_id: nid.to_string(),
        network_id: cli.network_id.clone(),
        data_dir: data_dir.to_path_buf(),
        privacy_mode: bootstrap.privacy_mode().await,
        started_at: std::time::Instant::now(),
        shutdown_tx: shutdown_tx.clone(),
        dns_resolver: bootstrap.dns().clone(),
        shard_location_index: shard_location_index_ref,
        consumer_provider_manager: consumer_provider_manager_ref,
        ngauge_bridge: ngauge_bits.map(|eb| {
            std::sync::Arc::new(blockmatrix::intelligence::ngauge_bridge::NGaugeBridge::new(
                eb.demand_tracker,
                eb.analytics,
                hypermesh_lib::MatrixPosition {
                    x: coord.x as f64,
                    y: coord.y as f64,
                    z: coord.z as f64,
                },
                hypermesh_lib::NetworkId::from_wire_str(&cli.network_id),
            ))
        }),
        // Phase F.1: not yet wired — these become Some(...) when the
        // node actually joins a federation.
        federation_manager: None,
        threshold_coordinator: None,

        transfer_coordinator: None,
        foundation_signing_key: None,
        dns_registrar: None,
        release_feed_subscriber: None,
        receipt_validator: std::sync::Arc::new(
            blockmatrix::assets::cross_chain::CrossChainReceiptValidator::new(),
        ),
        // Phase K.1: alpha-default inert — operators opt in by setting
        // these fields after constructing the daemon state when they
        // want capability-token auth or light-mode header sync.
        capability_token_issuer: None,
        revocation_registry: std::sync::Arc::new(blockmatrix::auth::RevocationRegistry::new()),
        light_sync_manager: None,
        catalog_registry: Some(catalog::wire_catalog_registry(types)),
        // P3 (F5): share the SAME inbox Arc the network PeerContext uses so
        // TAG_SHARE_INVITE deliveries are visible to `share.inbox`/`accept`.
        inbox_store: Some(share_inbox_store.clone()),
        message_store: Some(message_store),
        certificates,
        payments,
    });

    // Phase I.1: rebuild the cross-chain receipt index from any
    // receipts already on the local chain. This makes restart-recovery
    // deterministic — receipts written before a daemon restart remain
    // queryable via `chain.lookup_cross_receipt`.
    {
        let count = daemon_state
            .receipt_validator
            .rebuild_from_chain(&daemon_state.blockchain)
            .await;
        if count > 0 {
            tracing::info!(
                "CrossChainReceiptValidator: indexed {} receipt(s) from persisted chain",
                count
            );
        }
    }

    // With or without a network, a lent key goes when it expires.
    let key_desk = daemon_state.key_desk();
    tokio::spawn(async move { key_desk.expire_keys().await });

    let mut handler = ipc::RequestHandler::new();
    ipc::register_all(&mut handler, daemon_state.clone());

    let handler = std::sync::Arc::new(handler);

    let ipc_server = match ipc::IpcServer::new(handler.clone()) {
        Ok(server) => {
            let server = std::sync::Arc::new(server);
            let server_run = server.clone();
            tokio::spawn(async move {
                if let Err(e) = server_run.run().await {
                    warn!("IPC server error: {}", e);
                }
            });
            info!("IPC server started");
            Some(server)
        }
        Err(e) => {
            warn!("Failed to start IPC server: {e}");
            None
        }
    };

    info!("API access available via IPC (Unix socket). STOQ API bridge deferred until protocol discriminator is implemented.");

    register_default_dashboard(bootstrap, data_dir, nid, coord).await;

    // --- DNS self-registration from --name flag ---
    if let Some(ref name) = cli.name {
        if let Err(e) = register_node_dns_name(name, bootstrap, data_dir, nid, coord).await {
            warn!("DNS self-registration failed for '{}': {}", name, e);
        }
    }

    info!("Node running in {:?} mode", bootstrap.privacy_mode().await);
    info!("Press Ctrl+C to stop");

    #[cfg(unix)]
    let mut sigterm = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        Ok(sig) => Some(sig),
        Err(e) => {
            warn!("Failed to install SIGTERM handler: {}", e);
            None
        }
    };

    #[cfg(unix)]
    tokio::select! {
        result = tokio::signal::ctrl_c() => {
            if let Err(e) = result {
                warn!("Failed to listen for Ctrl+C: {}", e);
            }
            info!("SIGINT received, shutting down...");
        }
        _ = async {
            match sigterm.as_mut() {
                Some(sig) => { sig.recv().await; }
                None => std::future::pending::<()>().await,
            }
        } => {
            info!("SIGTERM received, shutting down...");
        }
        _ = shutdown_rx.changed() => {
            info!("Shutdown requested via IPC");
        }
    }

    #[cfg(not(unix))]
    tokio::select! {
        result = tokio::signal::ctrl_c() => {
            if let Err(e) = result {
                warn!("Failed to listen for Ctrl+C: {}", e);
            }
            info!("Ctrl+C received, shutting down...");
        }
        _ = shutdown_rx.changed() => {
            info!("Shutdown requested via IPC");
        }
    }

    // Close the STOQ transport FIRST so the accept loop + every per-peer
    // message loop unpark from quinn and return, dropping their connections
    // and the driver. Without this, a node with active peers hangs until the
    // QUIC idle-timeout (~30s) instead of exiting promptly.
    if let Some(network) = daemon_state.network.as_ref() {
        network.shutdown().await;
    }

    if let Some(server) = ipc_server {
        server.shutdown();
    }

    info!("Shutting down -- flushing persistence...");
    if let Err(e) = persistence.flush().await {
        warn!("Persistence flush error: {}", e);
    }
    if let Err(e) = persistence.shutdown().await {
        warn!("Persistence shutdown error: {}", e);
    }
    info!("Persistence flushed, shutdown complete.");

    Ok(())
}

/// NGauge handles carried back from `start_network` when the `intelligence`
/// feature is enabled.
struct NGaugeBits {
    demand_tracker: std::sync::Arc<blockmatrix::network::SwarmDemandTracker>,
    analytics: std::sync::Arc<std::sync::Mutex<ngauge::SwarmAnalytics>>,
}

/// Register a DNS name for this node on the local blockchain.
///
/// This replicates the `dns register` command logic so that nodes can
/// self-register their name at boot via `--name`.
async fn register_node_dns_name(
    name: &str,
    bootstrap: &NodeBootstrap,
    data_dir: &std::path::Path,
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
