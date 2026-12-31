// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Deleting a node: whatever it wrote, and nothing else that lies in its folder.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::cli::Cli;
use crate::local_node::{daemon_answers, data_dir, in_use, FolderLock};

/// What a node writes into its data folder, besides the one folder named after its id.
const WRITTEN: [&str; 15] = [
    "absent_peers.json",
    "assets",
    "called_peers.json",
    "certificates",
    "dropped_peers.json",
    "gateway.pem",
    "gateway_entry.json",
    "grants",
    "identity",
    "known_keys.json",
    "lent_keys",
    "shard_holders",
    "shard_maps",
    "waiting_invites",
    "trustchain",
];

pub(crate) async fn handle_destroy(unasked: bool, cli: &Cli) -> Result<()> {
    let folder = data_dir(cli)?;
    if !folder.exists() {
        eprintln!("Nothing to destroy: {} does not exist", folder.display());
        return Ok(());
    }
    if daemon_answers(cli).await? {
        bail!("a node is running. Stop it first, with `hypermesh disconnect`");
    }
    let Some(lock) = FolderLock::take(&folder)? else {
        return Err(in_use(&folder));
    };
    let mut parts = parts_of_a_node(&folder)?;
    if parts.is_empty() {
        eprintln!(
            "Nothing to destroy: there is no node in {}",
            folder.display()
        );
        return Ok(());
    }
    parts.extend(tls_key(cli));
    eprintln!("This deletes the node in {} for good:", folder.display());
    for part in &parts {
        eprintln!("  {}", part.display());
    }
    if !unasked && !confirmed()? {
        eprintln!("Nothing was deleted.");
        return Ok(());
    }
    for part in parts {
        let removed = if part.is_dir() {
            std::fs::remove_dir_all(&part)
        } else {
            std::fs::remove_file(&part)
        };
        removed.with_context(|| format!("failed to delete {}", part.display()))?;
    }
    drop(lock);
    let _ = std::fs::remove_file(folder.join("lock"));
    match std::fs::remove_dir(&folder) {
        Ok(()) => println!("Deleted {}", folder.display()),
        Err(_) => println!(
            "Deleted the node. What else is in {} is not the node's and stays",
            folder.display()
        ),
    }
    Ok(())
}

fn confirmed() -> Result<bool> {
    eprintln!("\nNobody can bring it back. Type 'yes' to go on:");
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(answer.trim() == "yes")
}

fn parts_of_a_node(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut parts = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let (path, name) = entry.map(|entry| (entry.path(), entry.file_name()))?;
        let name = name.to_string_lossy();
        // The node's own folder: named after its id, and by the alpha versions after its cell.
        let own = name.starts_with("node_") || path.join("blockchain").is_dir();
        if own || WRITTEN.contains(&&*name) {
            parts.push(path);
        }
    }
    parts.sort();
    Ok(parts)
}

/// The key of the node's connections, which STOQ keeps by port. It proves nothing about the node.
fn tls_key(cli: &Cli) -> Option<PathBuf> {
    let name = format!("stoq-node-{}", cli.stoq_port);
    let folder = dirs::home_dir()?.join(".stoq/certs").join(name);
    folder.exists().then_some(folder)
}
