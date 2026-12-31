// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What this node saw of the keys of nodes that changed theirs. Whoever has got hold of a key that
//! its node has replaced since is refused by everybody who met the node after the change.

use anyhow::{ensure, Context, Result};
use hypermesh_lib::sign;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use tracing::warn;

use crate::persistence::replace_file;

/// More nodes are not remembered. One entry takes about 150 bytes.
const MOST: usize = 10_000;

/// By node id, in one file.
#[derive(Debug, Clone, Default)]
pub struct KnownKeys {
    nodes: Arc<RwLock<BTreeMap<String, Seen>>>,
    file: Option<PathBuf>,
}

/// The longest public key seen of a node. A later one begins with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    length: usize,
    hash: String,
}

impl Seen {
    fn of(key: &[u8]) -> Self {
        Self {
            length: key.len(),
            hash: blake3::hash(key).to_hex().to_string(),
        }
    }
}

impl KnownKeys {
    /// The list of a node's data directory. An unreadable one is an error: going on without it
    /// would let old keys in again.
    pub fn in_data_dir(data_dir: &Path) -> Result<Self> {
        let file = data_dir.join("known_keys.json");
        let nodes = match std::fs::read(&file) {
            Ok(json) => serde_json::from_slice(&json)
                .with_context(|| format!("{} is damaged", file.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e).with_context(|| format!("read {}", file.display())),
        };
        Ok(Self {
            nodes: Arc::new(RwLock::new(nodes)),
            file: Some(file),
        })
    }

    /// Take `key`, which the node proved to hold, unless it is older than one seen before.
    pub fn take(&self, node_id: &str, key: &[u8]) -> Result<()> {
        let mut nodes = self.nodes.write().unwrap_or_else(PoisonError::into_inner);
        let seen = nodes.get(node_id);
        if let Some(seen) = seen {
            let begins = key.get(..seen.length).map(Seen::of);
            ensure!(
                begins.as_ref() == Some(seen),
                "node {node_id} has changed its key since: this is an older one, or another's"
            );
        }
        if sign::changes(key).is_empty() || seen.is_some_and(|seen| seen.length == key.len()) {
            return Ok(());
        }
        if seen.is_none() && nodes.len() >= MOST {
            warn!("{MOST} nodes changed their key; {node_id}'s change is not remembered");
            return Ok(());
        }
        nodes.insert(node_id.to_string(), Seen::of(key));
        match &self.file {
            Some(file) => replace_file(file, &serde_json::to_vec(&*nodes)?),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
#[path = "tests/known_keys.rs"]
mod tests;
