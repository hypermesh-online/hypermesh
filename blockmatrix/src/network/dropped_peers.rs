// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The peers this node's user disconnected from. They are neither dialled nor
//! let in until the user connects to them again.

use anyhow::Result;
use std::collections::BTreeSet;
use std::path::Path;

use crate::persistence::kept::Kept;

/// Shared by the dialling and the accepting side. Kept in one file, so that a
/// restart lets nobody back in.
#[derive(Debug, Clone, Default)]
pub struct DroppedPeers {
    nodes: Kept<BTreeSet<String>>,
}

impl DroppedPeers {
    /// The list of a node's data directory. An unreadable one is an error:
    /// going on without it would let the peers on it back in.
    pub fn in_data_dir(data_dir: &Path) -> Result<Self> {
        let nodes = Kept::in_file(data_dir.join("dropped_peers.json"))?;
        Ok(Self { nodes })
    }

    pub fn contains(&self, node_id: &str) -> bool {
        self.nodes.read(|nodes| nodes.contains(node_id))
    }

    pub fn list(&self) -> Vec<String> {
        self.nodes.read(|nodes| nodes.iter().cloned().collect())
    }

    /// It counts at once. An error says that a restart will not know of it.
    pub fn add(&self, node_id: &str) -> Result<()> {
        self.nodes.insist(|nodes| nodes.insert(node_id.to_string()))
    }

    /// The same goes for this.
    pub fn remove(&self, node_id: &str) -> Result<()> {
        self.nodes.insist(|nodes| nodes.remove(node_id))
    }
}

#[cfg(test)]
#[path = "tests/dropped_peers.rs"]
mod tests;
