// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Dashboard command dispatch -- deploy, list, info, init subcommands.

use std::path::Path;

use anyhow::{Context, Result};
use base64::Engine as _;
use serde_json::{json, Value};

use blockmatrix::dashboard::{deploy::collect_dashboard_files, parse_manifest, validate_manifest};

use crate::cli::{Cli, DashboardAction};
use crate::commands::ask::ask_node;

pub(crate) async fn dispatch_dashboard(action: DashboardAction, cli: &Cli) -> Result<()> {
    let (method, params) = match action {
        DashboardAction::Deploy { path } => ("dashboard.deploy", read_dashboard(&path)?),
        DashboardAction::List => ("dashboard.list", json!({})),
        DashboardAction::Info { name } => ("dashboard.info", json!({ "name": name })),
        DashboardAction::Init { name } => return init_dashboard(name),
    };
    ask_node(method, params, cli).await
}

/// The dashboard in a folder, as the node takes it.
fn read_dashboard(path: &Path) -> Result<Value> {
    let manifest_path = path.join("dashboard.toml");
    if !manifest_path.exists() {
        eprintln!("No dashboard.toml found in {}", path.display());
        std::process::exit(1);
    }
    let manifest_toml = std::fs::read_to_string(&manifest_path)
        .with_context(|| format!("Failed to read {}", manifest_path.display()))?;
    let manifest = parse_manifest(&manifest_toml).map_err(|e| anyhow::anyhow!(e))?;
    if let Err(errors) = validate_manifest(&manifest, path) {
        for e in &errors {
            eprintln!("Validation error: {e}");
        }
        std::process::exit(1);
    }
    let files = collect_dashboard_files(path, &manifest.access)
        .context("failed to collect dashboard files")?;
    if files.files().is_empty() {
        eprintln!("No files found in dashboard scope directories");
        std::process::exit(1);
    }
    let base64 = base64::engine::general_purpose::STANDARD;
    let files: serde_json::Map<String, Value> = files
        .files()
        .iter()
        .map(|(path, file)| (path.clone(), base64.encode(&file.content).into()))
        .collect();
    Ok(json!({
        "name": manifest.dashboard.name,
        "manifest_toml": manifest_toml,
        "files": files,
    }))
}

fn init_dashboard(name: Option<String>) -> Result<()> {
    let project_name = name.unwrap_or_else(|| "my-dashboard".to_string());
    let dir = std::path::PathBuf::from(&project_name);
    std::fs::create_dir_all(dir.join("dist/public"))?;
    std::fs::create_dir_all(dir.join("dist/private"))?;

    let manifest_toml = blockmatrix::dashboard::scaffold_manifest(&project_name);
    std::fs::write(dir.join("dashboard.toml"), &manifest_toml)?;

    std::fs::write(
        dir.join("dist/public/index.html"),
        blockmatrix::dashboard::scaffold_html(&project_name, "public"),
    )?;
    std::fs::write(
        dir.join("dist/private/index.html"),
        blockmatrix::dashboard::scaffold_html(&project_name, "private"),
    )?;

    println!("Created dashboard project at ./{project_name}/");
    println!("  dashboard.toml");
    println!("  dist/public/index.html");
    println!("  dist/private/index.html");
    println!("\nDeploy with: hypermesh dashboard deploy ./{project_name}/");
    Ok(())
}
