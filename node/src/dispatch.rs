// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Command dispatch -- routes CLI subcommands to their handlers.
//!
//! Only `connect`, and the commands that work without a daemon when none
//! runs, open the node on this machine. The rest ask the daemon.

use anyhow::{bail, Result};
use serde_json::json;

use blockmatrix::dns::domain::NO_JOINING;
use blockmatrix::ipc::IpcClient;

use crate::cli::{Cli, Commands, DnsAction, DomainAction};
use crate::commands::ask::{ask_node, service_ipc_call};
use crate::commands::{assets, connect, packages, payments, ping, print_json};
use crate::config::{handle_config, handle_destroy};
use crate::dispatch_dashboard::dispatch_dashboard;
use crate::dispatch_services::{
    dispatch_catalog, dispatch_gateway, dispatch_message, dispatch_ngauge, dispatch_peer,
    dispatch_share, dispatch_trustchain,
};
use crate::gateway_entry;
use crate::local_node::{daemon_answers, data_dir, LocalNode};

pub(crate) async fn dispatch_command(mut cli: Cli) -> Result<()> {
    let json = cli.json;
    let Some(command) = cli.command.take() else {
        return status(&cli).await;
    };
    match command {
        Commands::Start => {
            eprintln!("'start' is deprecated. Running as 'connect public --foreground'...");
            run_node(cli).await
        }
        Commands::Connect { privacy, .. } => {
            cli.privacy = privacy;
            run_node(cli).await
        }
        Commands::Disconnect => disconnect().await,
        Commands::Status => status(&cli).await,
        Commands::Store { path, controls } => assets::store(path, &controls, &cli).await,
        Commands::Fetch { asset_id, output } => assets::fetch(asset_id, output, &cli).await,
        Commands::Asset { action } => assets::dispatch(action, json).await,
        Commands::Peer { action } => dispatch_peer(action, json).await,
        Commands::Dns { action } => dispatch_dns(action, &cli).await,
        Commands::Domain { action } => dispatch_domain(action, &cli).await,
        Commands::Join { .. } => bail!("{NO_JOINING}"),
        Commands::Dashboard { action } => dispatch_dashboard(action, &cli).await,
        Commands::Caesar { action } => payments::dispatch(action, json).await,
        Commands::Trustchain { action } => dispatch_trustchain(action, json).await,
        Commands::NGauge { action } => dispatch_ngauge(action, json).await,
        Commands::Catalog { action } => dispatch_catalog(action, json).await,
        Commands::Package { action } => packages::dispatch(action, json).await,
        Commands::Gateway { action } => dispatch_gateway(action, json).await,
        Commands::Share { action } => dispatch_share(action, json).await,
        Commands::Message { action } => dispatch_message(action, json).await,
        Commands::Ping { target, count } => ping::run_ping(&target, count, &cli).await,
        Commands::Update { channel, version } => update(channel, version, json).await,
        Commands::Config { action } => handle_config(&action, &cli),
        Commands::Destroy { chaotic } => handle_destroy(chaotic, &cli).await,
    }
}

/// Be the daemon, until told to stop.
async fn run_node(mut cli: Cli) -> Result<()> {
    let Some(node) = LocalNode::unless_running(&cli).await? else {
        println!("Daemon already running.");
        return Ok(());
    };
    gateway_entry::enter(&mut cli, &node.data_dir).await?;
    connect::run_connect(&cli, node).await
}

async fn disconnect() -> Result<()> {
    let client = IpcClient::new();
    if !client.is_daemon_running().await {
        eprintln!("No daemon running.");
        std::process::exit(1);
    }
    client.call_ok("shutdown", json!({})).await?;
    println!("Daemon shutting down.");
    Ok(())
}

async fn status(cli: &Cli) -> Result<()> {
    let folder = data_dir(cli)?;
    if !folder.exists() && !daemon_answers(cli).await? {
        let socket = IpcClient::new().socket_path().display().to_string();
        bail!(
            "no daemon answers at {socket}, and there is no node in {}. Start one with \
             `hypermesh connect public`",
            folder.display()
        );
    }
    let Some(node) = LocalNode::unless_running(cli).await? else {
        service_ipc_call("status", json!({}), cli.json).await?;
        return tell_of_update().await;
    };
    print_json(&json!({
        "online": false,
        "node_id": node.id,
        "genesis": node.boot.genesis_block().hash,
        "chain_height": node.boot.blockchain().get_height().await,
    }))?;
    eprintln!("No daemon running. Start with: hypermesh connect public");
    Ok(())
}

/// Say so if the release feed has a newer version.
async fn tell_of_update() -> Result<()> {
    let client = IpcClient::new();
    let Ok(answer) = client.call_ok("system.check_update", json!({})).await else {
        return Ok(());
    };
    if let (Some(false), Some(version)) = (
        answer["up_to_date"].as_bool(),
        answer["available_version"].as_str(),
    ) {
        eprintln!("Update available: v{version}");
        if let Some(notes) = answer["release_notes_url"].as_str() {
            eprintln!("Release notes: {notes}");
        }
        eprintln!("Run 'hypermesh update --version {version}' to apply.");
    }
    Ok(())
}

/// Find the channel's newest version unless one is named, then have the daemon check it.
async fn update(channel: String, version: Option<String>, json: bool) -> Result<()> {
    let client = IpcClient::new();
    if !client.is_daemon_running().await {
        bail!("No daemon running. Start with: hypermesh connect public");
    }
    let version = match version {
        Some(version) => version,
        None => {
            let found = client.call_ok("system.check_update", json!({ "channel": channel }));
            match found.await?["available_version"].as_str() {
                Some(version) => version.to_string(),
                None => {
                    eprintln!(
                        "Nothing newer is known on channel '{channel}'. Name a version with \
                         --version."
                    );
                    return Ok(());
                }
            }
        }
    };
    let params = json!({ "version": version, "channel": channel });
    service_ipc_call("system.apply_update", params, json).await
}

async fn dispatch_dns(action: DnsAction, cli: &Cli) -> Result<()> {
    let (method, params) = match action {
        DnsAction::Register { name, addr, asset } => (
            "dns.register",
            json!({"name": name, "addr": addr, "asset": asset}),
        ),
        DnsAction::Resolve { name, owner } => {
            ("dns.resolve", json!({"name": name, "owner": owner}))
        }
        DnsAction::List => ("dns.list", json!({})),
    };
    ask_node(method, params, cli).await
}

async fn dispatch_domain(action: DomainAction, cli: &Cli) -> Result<()> {
    match action {
        DomainAction::Register { name, privacy } | DomainAction::Create { name, privacy } => {
            let params = json!({ "name": name, "privacy": format!("{privacy:?}") });
            ask_node("domain.register", params, cli).await
        }
        DomainAction::List => ask_node("domain.list", json!({}), cli).await,
        DomainAction::Nodes { .. } | DomainAction::Invite { .. } => bail!("{NO_JOINING}"),
    }
}
