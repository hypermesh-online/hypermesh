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
mod confine;
mod destroy;
mod dispatch;
mod dispatch_dashboard;
mod dispatch_services;
mod gateway_entry;
mod hardware;
mod local_node;
mod types;

use anyhow::Result;
use clap::Parser;
use tracing::Level;

use caesar_sdk::program::teller::Teller;
use cli::{Cli, Commands};

fn main() -> Result<()> {
    let mut cli = Cli::parse();

    // The daemon keeps a log. A command says what it was asked, and what went wrong.
    // Somebody at a terminal is told in plain words what matters (`commands/tell.rs`).
    let kept = !std::io::IsTerminal::is_terminal(&std::io::stderr());
    let is_daemon = matches!(
        cli.command,
        Some(Commands::Connect { .. } | Commands::Start)
    );
    let level = match () {
        _ if cli.debug => Level::DEBUG,
        _ if is_daemon && kept => Level::INFO,
        _ => Level::WARN,
    };
    tracing_subscriber::fmt()
        .with_max_level(level)
        .with_target(false)
        // Standard output is for what a command answers.
        .with_writer(std::io::stderr)
        .init();

    // `config init` writes the file the others read.
    if let Some(Commands::Config { action }) = &cli.command {
        return config::handle_config(action, &cli);
    }
    config::merge_config_into_cli(&mut cli)?;
    if is_daemon {
        trustchain::proof_of_state::clock_is_set()?;
    }
    let teller = match is_daemon {
        true => confine::before_the_network(&cli)?,
        false => None,
    };
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async {
        if let Some(line) = teller {
            cli.teller = Some(Teller::at(line)?.into());
        }
        dispatch::dispatch_command(cli).await
    })
}
