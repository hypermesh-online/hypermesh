// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Command dispatch -- routes CLI subcommands to their handlers.

use anyhow::Result;
use tracing::{info, warn};

use blockmatrix::bootstrap::NodeBootstrap;
use blockmatrix::ipc;
use blockmatrix::matrix::coordinate::MatrixCoordinate;
use blockmatrix::persistence::PersistenceManager;

use crate::cli::{Cli, Commands, DnsAction, DomainAction};
use crate::commands::assets;
use crate::commands::domain::{run_domain, run_join};
use crate::dispatch_services::{
    dispatch_catalog, dispatch_gateway, dispatch_message, dispatch_ngauge, dispatch_peer,
    dispatch_share, dispatch_trustchain,
};
use crate::gateway_entry;

#[allow(clippy::too_many_lines)]
pub(crate) async fn dispatch_command(
    mut cli: Cli,
    coord: MatrixCoordinate,
    nid: &str,
    data_dir: &std::path::Path,
    bootstrap: &NodeBootstrap,
    persistence: std::sync::Arc<PersistenceManager>,
) -> Result<()> {
    match cli.command {
        Some(Commands::Start) => {
            eprintln!(
                "'start' is deprecated. Use 'hypermesh connect public --foreground' instead."
            );
            eprintln!("Running as 'connect public --foreground'...");
            gateway_entry::enter(&mut cli, data_dir).await?;
            crate::commands::connect::run_connect(
                &cli,
                coord,
                nid,
                data_dir,
                bootstrap,
                persistence,
            )
            .await?;
        }
        Some(Commands::Connect { privacy, .. }) => {
            cli.privacy = privacy;
            let client = ipc::IpcClient::new();
            if client.is_daemon_running().await {
                println!("Daemon already running.");
                return Ok(());
            }
            gateway_entry::enter(&mut cli, data_dir).await?;
            crate::commands::connect::run_connect(
                &cli,
                coord,
                nid,
                data_dir,
                bootstrap,
                persistence,
            )
            .await?;
        }
        Some(Commands::Disconnect) => {
            let client = ipc::IpcClient::new();
            if !client.is_daemon_running().await {
                eprintln!("No daemon running.");
                std::process::exit(1);
            }
            match client.call("shutdown", serde_json::json!({})).await {
                Ok(_) => println!("Daemon shutting down."),
                Err(e) => eprintln!("Failed to send shutdown: {e}"),
            }
        }
        Some(Commands::Status) => {
            dispatch_status(bootstrap, cli.json).await;
        }
        Some(Commands::SetPrivacy { mode }) => {
            let client = ipc::IpcClient::new();
            if client.is_daemon_running().await {
                let mode_str = format!("{mode:?}");
                match client
                    .call_ok("set_privacy", serde_json::json!({"mode": mode_str}))
                    .await
                {
                    Ok(resp) => println!(
                        "{}",
                        serde_json::to_string_pretty(&resp).unwrap_or_default()
                    ),
                    Err(e) => eprintln!("Error: {e}"),
                }
            } else {
                let new_mode = mode.into();
                info!("Transitioning to {:?} mode...", new_mode);
                bootstrap.set_privacy_mode(new_mode).await?;
                info!("Privacy mode updated successfully");
            }
        }
        Some(Commands::Store { path, controls }) => {
            assets::store(path, &controls, bootstrap, data_dir, nid).await?;
        }
        Some(Commands::Fetch { asset_id, output }) => {
            assets::fetch(asset_id, output, data_dir, nid).await?;
        }
        Some(Commands::Asset { action }) => {
            assets::dispatch(action, cli.json).await?;
        }
        Some(Commands::Peer { action }) => {
            dispatch_peer(action, cli.json).await?;
        }
        Some(Commands::Dns { action }) => {
            dispatch_dns(action, bootstrap, data_dir, nid).await?;
        }
        Some(Commands::Domain { action }) => {
            dispatch_domain(action, bootstrap, data_dir, nid).await?;
        }
        Some(Commands::Join { network, invite }) => {
            let client = ipc::IpcClient::new();
            if client.is_daemon_running().await {
                match client
                    .call_ok(
                        "domain.join",
                        serde_json::json!({
                            "domain": network,
                            "invite": invite,
                        }),
                    )
                    .await
                {
                    Ok(resp) => println!(
                        "{}",
                        serde_json::to_string_pretty(&resp).unwrap_or_default()
                    ),
                    Err(e) => eprintln!("Error: {e}"),
                }
            } else {
                run_join(&network, invite.as_deref(), nid, data_dir).await?;
            }
        }
        Some(Commands::Config { .. }) => {
            unreachable!("config commands handled before bootstrap");
        }
        Some(Commands::Dashboard { action }) => {
            crate::dispatch_dashboard::dispatch_dashboard(action, bootstrap, data_dir, nid).await?;
        }
        Some(Commands::Caesar { action }) => {
            crate::commands::payments::dispatch(action, cli.json).await?;
        }
        Some(Commands::Trustchain { action }) => {
            dispatch_trustchain(action, cli.json).await?;
        }
        Some(Commands::NGauge { action }) => {
            dispatch_ngauge(action, cli.json).await?;
        }
        Some(Commands::Catalog { action }) => {
            dispatch_catalog(action, cli.json).await?;
        }
        Some(Commands::Package { action }) => {
            crate::commands::packages::dispatch(action, cli.json).await?;
        }
        Some(Commands::Gateway { action }) => {
            dispatch_gateway(action, cli.json).await?;
        }
        Some(Commands::Share { action }) => {
            dispatch_share(action, cli.json).await?;
        }
        Some(Commands::Message { action }) => {
            dispatch_message(action, cli.json).await?;
        }
        Some(Commands::Destroy { .. }) => {
            unreachable!("destroy handled before bootstrap");
        }
        Some(Commands::Ping { .. }) => {
            unreachable!("ping handled before bootstrap");
        }
        Some(Commands::Update { channel, version }) => {
            dispatch_update(channel, version, cli.json).await;
        }
        None => {
            info!("Node initialized successfully. Use 'connect' to run or 'status' to check.");
        }
    }
    Ok(())
}

async fn dispatch_status(bootstrap: &NodeBootstrap, json: bool) {
    let client = ipc::IpcClient::new();
    if client.is_daemon_running().await {
        match client.call_ok("status", serde_json::json!({})).await {
            Ok(resp) => println!(
                "{}",
                serde_json::to_string_pretty(&resp).unwrap_or_default()
            ),
            Err(e) => eprintln!("Error: {e}"),
        }
        // Phase J.1 — surface update-available banner alongside status.
        if let Ok(update_resp) = client
            .call_ok("system.check_update", serde_json::json!({}))
            .await
        {
            if update_resp.get("up_to_date").and_then(|v| v.as_bool()) == Some(false) {
                if let Some(version) = update_resp
                    .get("available_version")
                    .and_then(|v| v.as_str())
                {
                    let notes = update_resp
                        .get("release_notes_url")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    eprintln!("Update available: v{version}");
                    if !notes.is_empty() {
                        eprintln!("Release notes: {notes}");
                    }
                    eprintln!("Run 'hypermesh update --version {version}' to apply.");
                }
            }
        }
    } else if json {
        let height = bootstrap.blockchain().get_height().await;
        let privacy = format!("{:?}", bootstrap.privacy_mode().await);
        let status = serde_json::json!({
            "online": false,
            "genesis": bootstrap.genesis_block().hash,
            "chain_height": height,
            "privacy_mode": privacy,
            "self_sufficient": true,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&status).unwrap_or_default()
        );
    } else {
        info!("Node Status (offline):");
        info!("  Genesis: {}", bootstrap.genesis_block().hash);
        info!(
            "  Blockchain height: {}",
            bootstrap.blockchain().get_height().await
        );
        info!("  Privacy mode: {:?}", bootstrap.privacy_mode().await);
        info!("  Self-sufficient: yes");
        eprintln!("No daemon running. Start with: hypermesh connect public");
    }
}

/// Phase J.1 — `hypermesh update [--channel=...] [--version=...]`.
///
/// Resolves the requested version (or the channel's latest if omitted)
/// via `system.check_update`, then asks the daemon to validate +
/// apply via `system.apply_update`. Apply is a no-op placeholder in
/// alpha — see `ipc::handlers::system` for the deferred binary-swap
/// path.
async fn dispatch_update(channel: String, version: Option<String>, json: bool) {
    let client = ipc::IpcClient::new();
    if !client.is_daemon_running().await {
        eprintln!("No daemon running. Start with: hypermesh connect public");
        std::process::exit(1);
    }

    let target_version = match version {
        Some(v) => v,
        None => match client
            .call_ok(
                "system.check_update",
                serde_json::json!({"channel": channel}),
            )
            .await
        {
            Ok(resp) => match resp.get("available_version").and_then(|v| v.as_str()) {
                Some(v) => v.to_string(),
                None => {
                    eprintln!(
                        "Already up to date on channel '{channel}'. Run with \
                         --version to force a specific entry."
                    );
                    return;
                }
            },
            Err(e) => {
                eprintln!("check_update failed: {e}");
                return;
            }
        },
    };

    match client
        .call_ok(
            "system.apply_update",
            serde_json::json!({
                "version": target_version,
                "channel": channel,
            }),
        )
        .await
    {
        Ok(resp) => {
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&resp).unwrap_or_default()
                );
            } else {
                println!("Update plan validated for v{target_version}.");
                if let Some(hash) = resp.get("expected_binary_hash").and_then(|v| v.as_str()) {
                    println!("  Expected binary hash: {hash}");
                }
                if let Some(notes) = resp.get("release_notes_url").and_then(|v| v.as_str()) {
                    println!("  Release notes: {notes}");
                }
                if resp.get("applied").and_then(|v| v.as_bool()) == Some(false) {
                    println!(
                        "  (Binary swap deferred — see notes; opt-in foundation key + \
                         download URL configuration required.)"
                    );
                }
            }
        }
        Err(e) => eprintln!("apply_update failed: {e}"),
    }
}

async fn dispatch_dns(
    action: DnsAction,
    bootstrap: &NodeBootstrap,
    data_dir: &std::path::Path,
    nid: &str,
) -> Result<()> {
    let client = ipc::IpcClient::new();
    if client.is_daemon_running().await {
        let result = match &action {
            DnsAction::Register { name, addr, asset } => {
                client
                    .call_ok(
                        "dns.register",
                        serde_json::json!({"name": name, "addr": addr, "asset": asset}),
                    )
                    .await
            }
            DnsAction::Resolve { name, owner } => {
                client
                    .call_ok(
                        "dns.resolve",
                        serde_json::json!({"name": name, "owner": owner}),
                    )
                    .await
            }
            DnsAction::List => client.call_ok("dns.list", serde_json::json!({})).await,
        };
        match result {
            Ok(resp) => println!(
                "{}",
                serde_json::to_string_pretty(&resp).unwrap_or_default()
            ),
            Err(e) => anyhow::bail!("{e}"),
        }
    } else {
        crate::commands::dns::run_dns(action, bootstrap, data_dir, nid).await?;
    }
    Ok(())
}

async fn dispatch_domain(
    action: DomainAction,
    bootstrap: &NodeBootstrap,
    data_dir: &std::path::Path,
    nid: &str,
) -> Result<()> {
    let client = ipc::IpcClient::new();
    if client.is_daemon_running().await {
        let result = match &action {
            DomainAction::Register { name, privacy } => {
                client
                    .call_ok(
                        "domain.register",
                        serde_json::json!({
                            "name": name,
                            "privacy": format!("{privacy:?}"),
                        }),
                    )
                    .await
            }
            DomainAction::List => client.call_ok("domain.list", serde_json::json!({})).await,
            _ => {
                run_domain(action, bootstrap, data_dir, nid).await?;
                return Ok(());
            }
        };
        match result {
            Ok(resp) => println!(
                "{}",
                serde_json::to_string_pretty(&resp).unwrap_or_default()
            ),
            Err(e) => {
                warn!("IPC domain call failed ({e}), falling back to offline");
                run_domain(action, bootstrap, data_dir, nid).await?;
            }
        }
    } else {
        run_domain(action, bootstrap, data_dir, nid).await?;
    }
    Ok(())
}
