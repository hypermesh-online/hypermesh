// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use anyhow::Result;
use std::io::Write;
use std::sync::Arc;
use tracing::{error, info};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use gateway::config::{GatewayConfig, StoqAuthMode};
use gateway::limits::Limits;
use gateway::router::GatewayRouter;
use gateway::server::Server;
use gateway::stoq_bridge::{StoqBridge, StoqBridgeConfig};
use gateway::stoq_listener::StoqListener;
use gateway::web::Web;

/// Resolve the directory used to persist this gateway node's FALCON-1024
/// identity in full-STOQ-PoS mode. Uses `HYPERMESH_DATA` if set, else
/// `~/.hypermesh/gateway`. The identity is loaded on restart so the
/// gateway keeps a stable node id.
fn gateway_identity_dir() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("HYPERMESH_DATA") {
        return std::path::PathBuf::from(dir).join("gateway");
    }
    let home = std::env::var("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from("."));
    home.join(".hypermesh").join("gateway")
}

/// Build the FALCON-1024 signer + TrustChain proof provider for
/// full-STOQ-PoS mode. Returns an error if the identity cannot be
/// loaded/created.
fn build_pos_identity() -> Result<(
    Arc<dyn hypermesh_lib::NodeSigner>,
    Arc<dyn hypermesh_lib::StateProofProvider>,
)> {
    let data_dir = gateway_identity_dir();
    std::fs::create_dir_all(&data_dir)?;
    let identity = trustchain::identity::FalconIdentity::load_or_create(&data_dir)?;
    let node_id = identity.node_id.clone();
    let signer: Arc<dyn hypermesh_lib::NodeSigner> = Arc::new(identity);
    let proof_provider: Arc<dyn hypermesh_lib::StateProofProvider> = Arc::new(
        trustchain::proof_of_state::TrustChainProofProvider::new(node_id, signer.clone()),
    );
    Ok((signer, proof_provider))
}

/// What `--version` and `--help` print. Anything else starts the gateway.
fn about(argument: &str) -> Option<String> {
    let version = concat!("gateway ", env!("CARGO_PKG_VERSION"));
    match argument {
        "--version" | "-V" => Some(version.into()),
        "--help" | "-h" => Some(format!(
            "{version}\nThe HTTP/3 entrance to a HyperMesh network.\n\n\
             Usage: gateway [--config <gateway.toml>]\n\n\
             Without a file, the settings come from GATEWAY_* environment variables."
        )),
        _ => None,
    }
}

/// Parse `--config <path>` from CLI arguments.
/// Returns `Some(path)` if found, `None` otherwise.
fn parse_config_path() -> Option<std::path::PathBuf> {
    let args: Vec<String> = std::env::args().collect();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--config" {
            if let Some(path) = args.get(i + 1) {
                return Some(std::path::PathBuf::from(path));
            }
        }
        i += 1;
    }
    None
}

#[tokio::main]
async fn main() -> Result<()> {
    if let Some(said) = std::env::args().nth(1).as_deref().and_then(about) {
        // Whoever reads it may stop after the first line.
        let _ = writeln!(std::io::stdout(), "{said}");
        return Ok(());
    }

    // Initialize rustls crypto provider
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    // Initialize logging
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "gateway=info,h3=info,quinn=info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    info!("Starting HyperMesh HTTP/3 Gateway");

    // Load configuration from --config file or fall back to environment variables
    let config = if let Some(config_path) = parse_config_path() {
        info!("Loading configuration from file: {}", config_path.display());
        GatewayConfig::from_file(&config_path)?
    } else {
        info!("Loading configuration from environment variables (defaults)");
        GatewayConfig::from_env()?
    };
    info!("Configuration loaded: listening on {}", config.listen_addr);

    // Initialize router
    let router = Arc::new(GatewayRouter::new(&config).await?);
    info!("Router initialized with backends:");
    info!("  - TrustChain: {}", config.trustchain_addr);
    info!("  - BlockMatrix: {}", config.blockmatrix_addr);
    info!("  - Caesar: {}", config.caesar_addr);
    info!("  - Catalog: {}", config.catalog_addr);

    let limits = Limits::new(config.limits.clone());
    let web = Web::bind(&config, router.clone(), limits.clone()).await?;
    let server = Server::bind(&config, router, limits)?;

    // Start STOQ listener if configured (graceful degradation on failure)
    let stoq_bridge: Option<Arc<StoqBridge>> = if let Some(stoq_addr) = config.stoq_listen_addr {
        let bridge_config = StoqBridgeConfig {
            bind_addr: stoq_addr,
            max_connections: config.stoq_max_connections,
            auth_mode: config.stoq_auth_mode,
            ..StoqBridgeConfig::default()
        };

        // F8: choose the constructor based on the configured auth mode.
        // FullStoqPos installs a FALCON identity + proof provider so the
        // listener can enforce a bilateral PoS handshake; HttpProxy skips it.
        let bridge_result = match config.stoq_auth_mode {
            StoqAuthMode::FullStoqPos => {
                info!("STOQ auth mode: full-stoq-pos (bilateral PoS handshake required)");
                match build_pos_identity() {
                    Ok((signer, proof_provider)) => {
                        info!("Gateway FALCON identity: {}", signer.node_id());
                        StoqBridge::new_with_pos(bridge_config, signer, proof_provider).await
                    }
                    Err(e) => Err(e),
                }
            }
            StoqAuthMode::HttpProxy => {
                info!("STOQ auth mode: http-proxy (no PoS handshake — passthrough)");
                StoqBridge::new(bridge_config).await
            }
        };

        match bridge_result {
            Ok(bridge) => {
                let bridge = Arc::new(bridge);
                info!("STOQ bridge listening on {}", stoq_addr);
                Some(bridge)
            }
            Err(e) => {
                error!(
                    "Failed to start STOQ bridge on {}: {} — continuing with HTTP/3 only",
                    stoq_addr, e
                );
                None
            }
        }
    } else {
        info!("STOQ listener disabled by configuration");
        None
    };

    // Spawn STOQ accept loop in the background (if bridge started successfully)
    let stoq_handle = stoq_bridge.as_ref().map(|bridge| {
        let listener = StoqListener::new(Arc::clone(bridge));
        tokio::spawn(async move {
            if let Err(e) = listener
                .run(|info| async move {
                    info!(
                        connection_id = %info.connection_id,
                        remote = %info.remote_addr,
                        privacy = ?info.privacy_mode,
                        scope = ?info.blockchain_scope,
                        "Processing STOQ connection"
                    );
                    Ok(())
                })
                .await
            {
                error!("STOQ listener stopped: {}", e);
            }
        })
    });

    // Spawn STOQ bridge maintenance loop (stale connection cleanup & metrics)
    if let Some(ref bridge) = stoq_bridge {
        let b = Arc::clone(bridge);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(30));
            loop {
                interval.tick().await;
                let pruned = b.cleanup_stale();
                let stats = b.bridge_stats();
                if stats.active_connections > 0 || pruned > 0 {
                    info!(
                        active = stats.active_connections,
                        accepted = stats.connections_accepted,
                        bytes = stats.bytes_bridged,
                        errors = stats.errors,
                        "STOQ bridge metrics"
                    );
                }
            }
        });
    }

    let stop = told_to_stop()?;
    info!("Gateway ready — press Ctrl+C to stop");
    let (stopping, stopped) = tokio::sync::watch::channel(false);
    let web = web.map(|web| tokio::spawn(web.serve(stopped)));
    server.serve(stop).await;
    let _ = stopping.send(true);
    if let Some(web) = web {
        let _ = tokio::time::timeout(gateway::server::DRAIN, web).await;
    }

    // Shutdown STOQ bridge gracefully
    if let Some(bridge) = stoq_bridge.as_ref() {
        info!("Shutting down STOQ bridge...");
        bridge.shutdown().await;
    }
    if let Some(handle) = stoq_handle {
        handle.abort();
    }

    info!("Gateway stopped");
    Ok(())
}

/// Ends when somebody presses Ctrl+C, or when the system asks the gateway to stop.
#[cfg(unix)]
fn told_to_stop() -> Result<impl std::future::Future<Output = ()>> {
    use tokio::signal::unix::{signal, SignalKind};
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    })
}

#[cfg(not(unix))]
fn told_to_stop() -> Result<impl std::future::Future<Output = ()>> {
    Ok(async {
        let _ = tokio::signal::ctrl_c().await;
    })
}
