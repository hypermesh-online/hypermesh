// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The peers this node's user disconnected from. They are neither dialled nor
//! let in until the user connects to them again.

use anyhow::{Context, Result};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use crate::persistence::replace_file;

/// Shared by the dialling and the accepting side. Kept in one file, so that a
/// restart lets nobody back in.
#[derive(Debug, Clone, Default)]
pub struct DroppedPeers {
    nodes: Arc<RwLock<BTreeSet<String>>>,
    file: Option<PathBuf>,
}

impl DroppedPeers {
    /// The list of a node's data directory. An unreadable one is an error:
    /// going on without it would let the peers on it back in.
    pub fn in_data_dir(data_dir: &Path) -> Result<Self> {
        let file = data_dir.join("dropped_peers.json");
        let nodes = match std::fs::read(&file) {
            Ok(json) => serde_json::from_slice(&json)
                .with_context(|| format!("{} is damaged", file.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeSet::new(),
            Err(e) => return Err(e).with_context(|| format!("read {}", file.display())),
        };
        Ok(Self {
            nodes: Arc::new(RwLock::new(nodes)),
            file: Some(file),
        })
    }

    pub fn contains(&self, node_id: &str) -> bool {
        let nodes = self.nodes.read().unwrap_or_else(PoisonError::into_inner);
        nodes.contains(node_id)
    }

    pub fn list(&self) -> Vec<String> {
        let nodes = self.nodes.read().unwrap_or_else(PoisonError::into_inner);
        nodes.iter().cloned().collect()
    }

    pub fn add(&self, node_id: &str) -> Result<()> {
        self.change(|nodes| nodes.insert(node_id.to_string()))
    }

    pub fn remove(&self, node_id: &str) -> Result<()> {
        self.change(|nodes| nodes.remove(node_id))
    }

    fn change(&self, edit: impl FnOnce(&mut BTreeSet<String>) -> bool) -> Result<()> {
        let mut nodes = self.nodes.write().unwrap_or_else(PoisonError::into_inner);
        let mut changed = nodes.clone();
        if !edit(&mut changed) {
            return Ok(());
        }
        if let Some(file) = &self.file {
            replace_file(file, &serde_json::to_vec(&changed)?)?;
        }
        *nodes = changed;
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests/dropped_peers.rs"]
mod tests;
