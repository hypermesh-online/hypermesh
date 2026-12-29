// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Configuration loading, merging, and management subcommands.

use anyhow::{Context, Result};

use blockmatrix::ipc;

use crate::cli::{Cli, ConfigCommand};

/// Load config from `--config` path or the default location.
pub(crate) fn load_config(cli: &Cli) -> Result<ipc::HypermeshConfig> {
    match &cli.config {
        Some(path) => ipc::HypermeshConfig::load_from(path),
        None => ipc::HypermeshConfig::load(),
    }
    .map_err(anyhow::Error::msg)
}

/// Parse a string value as JSON; fall back to a JSON string if it fails.
pub(crate) fn parse_config_value(raw: &str) -> serde_json::Value {
    serde_json::from_str(raw).unwrap_or_else(|_| serde_json::Value::String(raw.to_string()))
}

pub(crate) fn merge_config_into_cli(cli: &mut Cli) -> Result<()> {
    if let Some(path) = cli.config.as_ref().filter(|path| !path.exists()) {
        anyhow::bail!("there is no config file {}", path.display());
    }
    let config = load_config(cli)?;
    if cli.coord_x == 0 && config.node.coord_x != 0 {
        cli.coord_x = config.node.coord_x;
    }
    if cli.coord_y == 0 && config.node.coord_y != 0 {
        cli.coord_y = config.node.coord_y;
    }
    if cli.coord_z == 0 && config.node.coord_z != 0 {
        cli.coord_z = config.node.coord_z;
    }
    if cli.stoq_port == 9292 && config.network.stoq_port != 9292 {
        cli.stoq_port = config.network.stoq_port;
    }
    if cli.data_dir == "~/.blockmatrix" && config.node.data_dir != "~/.blockmatrix" {
        cli.data_dir = config.node.data_dir.clone();
    }
    if cli.bootstrap.is_empty() && !config.network.bootstrap_nodes.is_empty() {
        cli.bootstrap = config.network.bootstrap_nodes.clone();
    }
    if !cli.reflector && config.network.reflector {
        cli.reflector = true;
    }
    Ok(())
}

pub(crate) fn handle_config(action: &ConfigCommand, cli: &Cli) -> Result<()> {
    match action {
        ConfigCommand::Show => {
            let config = load_config(cli)?;
            let output =
                serde_json::to_string_pretty(&config).context("failed to serialize config")?;
            println!("{output}");
        }
        ConfigCommand::Get { key } => {
            let config = load_config(cli)?;
            let value = serde_json::to_value(&config).context("failed to serialize config")?;
            match ipc::config::get_dotpath(&value, key) {
                Some(v) => {
                    let output =
                        serde_json::to_string_pretty(v).context("failed to format value")?;
                    println!("{output}");
                }
                None => {
                    eprintln!("Key not found: {key}");
                    std::process::exit(1);
                }
            }
        }
        ConfigCommand::Set { key, value } => {
            let config = load_config(cli)?
                .with(key, parse_config_value(value))
                .map_err(anyhow::Error::msg)?;
            match &cli.config {
                Some(path) => config.save_to(path).map_err(|e| anyhow::anyhow!("{e}"))?,
                None => config.save().map_err(|e| anyhow::anyhow!("{e}"))?,
            }
            println!("Set {key} = {value}");
        }
        ConfigCommand::Init => {
            let config = ipc::HypermeshConfig::default();
            let path = match &cli.config {
                Some(p) => p.clone(),
                None => ipc::HypermeshConfig::default_path(),
            };
            anyhow::ensure!(
                !path.exists(),
                "{} is there already, with your settings. Move it away to begin with the defaults",
                path.display()
            );
            config.save_to(&path).map_err(|e| anyhow::anyhow!("{e}"))?;
            println!("Created {}", path.display());
        }
    }
    Ok(())
}
