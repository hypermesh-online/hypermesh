// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! BlockMatrix Node Binary
//!
//! CORRECT ARCHITECTURE: TrustChain + BlockMatrix unified bootstrap
//!
//! Every node starts with:
//! 1. Unique genesis block (a `BaseSystem(Blockchain)` marker asset; hardware and Device Identity assets follow in block 1)
//! 2. Self-signed localhost certificate
//! 3. DNS initialized with localhost -> ::1
//! 4. Privacy mode: Private (localhost only) by default
//!
//! Network participation is OPTIONAL based on privacy mode transition.

mod bootstrap;
mod cli;
mod commands;
mod config;
mod dispatch;
mod dispatch_dashboard;
mod dispatch_services;
mod gateway_entry;
mod hardware;
mod types;

use anyhow::{Context, Result};
use clap::Parser;
use tracing::{info, warn, Level};

use blockmatrix::bootstrap as bootstrap_lib;
use blockmatrix::bootstrap::node_id;
use blockmatrix::matrix::coordinate::MatrixCoordinate;

use cli::{Cli, Commands};
use commands::dns::extract_dns_from_blockchain;
use config::{handle_config, handle_destroy, merge_config_into_cli};
use dispatch::dispatch_command;

#[tokio::main]
async fn main() -> Result<()> {
    let mut cli = Cli::parse();

    let level = if cli.debug { Level::DEBUG } else { Level::INFO };
    tracing_subscriber::fmt()
        .with_max_level(level)
        .with_target(false)
        // Standard output is for what a command answers.
        .with_writer(std::io::stderr)
        .init();

    // --- Handle Config subcommand early (no bootstrap needed) ---
    if let Some(Commands::Config { ref action }) = cli.command {
        return handle_config(action, &cli);
    }

    // --- Handle Destroy subcommand (no bootstrap needed) ---
    if let Some(Commands::Destroy { chaotic }) = &cli.command {
        return handle_destroy(*chaotic, &cli);
    }

    // --- Handle Ping subcommand early (no bootstrap needed) ---
    if matches!(cli.command, Some(Commands::Ping { .. })) {
        merge_config_into_cli(&mut cli);
        if let Some(Commands::Ping { ref target, count }) = cli.command {
            return commands::ping::run_ping(target, count, &cli).await;
        }
    }

    // --- Merge config file with CLI flags (CLI wins) ---
    merge_config_into_cli(&mut cli);

    let data_dir = if cli.data_dir.starts_with('~') {
        let home = dirs::home_dir().context("could not determine home directory")?;
        home.join(&cli.data_dir[2..])
    } else {
        std::path::PathBuf::from(&cli.data_dir)
    };

    // D5 "node ≡ asset ≡ index": the data dir is keyed by the device IDENTITY,
    // not the matrix coordinate. Chicken-and-egg — the key is derived from the
    // identity, but the identity is loaded from disk — is resolved by ordering:
    //   1. identity lives at a coordinate-independent `data_dir/identity/`
    //      (adopting a legacy in-tree copy if this is a pre-migration install),
    //   2. load/create it and derive `device_node_id`,
    //   3. key the data dir by that identity, adopting a legacy coord-keyed
    //      state dir so an existing install keeps its chain,
    //   4. derive the matrix cell from the identity (CLI coords may override).
    // The `node_{x}_{y}_{z}` string survives ONLY as the legacy lookup key.
    let coord_override = cli.coord_x != 0 || cli.coord_y != 0 || cli.coord_z != 0;
    let cli_coord = MatrixCoordinate::new(cli.coord_x, cli.coord_y, cli.coord_z)?;
    let legacy_key = node_id(&cli_coord);

    // Keys, lent keys, messages and private assets all live in here.
    if let Err(e) = hypermesh_lib::private_dir(&data_dir) {
        anyhow::bail!(
            "{} cannot be closed to other users: {e}",
            data_dir.display()
        );
    }

    // Step 1 + 2: coordinate-independent identity, then derive the device id.
    let identity_dir = bootstrap_lib::adopt_legacy_identity(&data_dir, &legacy_key)?;
    let device_node_id =
        blockmatrix::identity::FalconIdentity::load_or_create(&identity_dir)?.node_id;

    // Step 3: the data-dir key IS the device identity. Adopt legacy state.
    let nid = bootstrap_lib::state_dir_key(&device_node_id);
    bootstrap_lib::adopt_legacy_state_dir(&data_dir, &legacy_key, &nid)?;

    // Step 4: matrix cell.
    let coord = if coord_override {
        info!(
            "Matrix cell OVERRIDE via CLI: ({}, {}, {})",
            cli_coord.x, cli_coord.y, cli_coord.z
        );
        cli_coord
    } else {
        let derived = MatrixCoordinate::derive_cell(&device_node_id);
        info!(
            "Matrix cell DERIVED from device identity {}...: ({}, {}, {})",
            &device_node_id[..16.min(device_node_id.len())],
            derived.x,
            derived.y,
            derived.z
        );
        derived
    };

    let metadata_path = data_dir.join(&nid).join("blockchain").join("metadata.json");
    let has_persisted_state = metadata_path.exists();

    let (boot, persistence) = if has_persisted_state {
        bootstrap::resume_node(
            &data_dir,
            &nid,
            &identity_dir,
            coord,
            cli.require_hardware_auth,
        )
        .await?
    } else {
        bootstrap::fresh_boot(
            &data_dir,
            &nid,
            &identity_dir,
            coord,
            &device_node_id,
            cli.require_hardware_auth,
        )
        .await?
    };

    let names = blockmatrix::dns::local_names::LocalNames::new(boot.dns(), &data_dir, &nid);
    match names.restore().await {
        Ok(count) => info!("Restored {count} registered name(s)"),
        Err(e) => warn!("Registered names not restored: {e:#}"),
    }
    extract_dns_from_blockchain(boot.dns(), &boot).await;
    boot.verify_self_sufficient().await?;

    info!("=== Node Bootstrap Complete ===");
    info!("Genesis Block: {}", boot.genesis_block().hash);
    info!(
        "Certificate: {} (self-signed)",
        boot.localhost_certificate().subject
    );
    info!("Privacy Mode: {:?}", boot.privacy_mode().await);
    info!(
        "Persisted: {}",
        if has_persisted_state {
            "resumed from disk"
        } else {
            "fresh (saved)"
        }
    );

    let dns_records = boot.dns().all_records().await;
    for (name, addr) in dns_records {
        info!("DNS: {} -> {}", name, addr);
    }

    dispatch_command(cli, coord, &nid, &data_dir, &boot, persistence).await
}
