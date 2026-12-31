// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What this node saw of the keys of nodes that changed theirs. Whoever has got hold of a key that
//! its node has replaced since is refused by everybody who met the node after the change.

use anyhow::{ensure, Result};
use hypermesh_lib::sign;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use tracing::warn;

use crate::persistence::kept::Kept;

/// More nodes are not remembered. One entry takes about 150 bytes.
const MOST: usize = 10_000;

/// By node id, in one file.
#[derive(Debug, Clone, Default)]
pub struct KnownKeys {
    nodes: Kept<Nodes>,
}

type Nodes = BTreeMap<String, Seen>;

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
        let nodes = Kept::in_file(data_dir.join("known_keys.json"))?;
        Ok(Self { nodes })
    }

    /// Take `key`, which the node proved to hold, unless it is older than one seen before.
    pub fn take(&self, node_id: &str, key: &[u8]) -> Result<()> {
        if !self.nodes.read(|nodes| is_new(nodes, node_id, key))? {
            return Ok(());
        }
        let mut allowed = Ok(false);
        self.nodes.change(|nodes| {
            allowed = is_new(nodes, node_id, key);
            let new = matches!(allowed, Ok(true));
            if new {
                nodes.insert(node_id.to_string(), Seen::of(key));
            }
            new
        })?;
        allowed.map(|_| ())
    }
}

/// Whether `key` is a change to remember. An error if it is older than one seen before.
fn is_new(nodes: &Nodes, node_id: &str, key: &[u8]) -> Result<bool> {
    let seen = nodes.get(node_id);
    if let Some(seen) = seen {
        let begins = key.get(..seen.length).map(Seen::of);
        ensure!(
            begins.as_ref() == Some(seen),
            "node {node_id} has changed its key since: this is an older one, or another's"
        );
    }
    if sign::changes(key).is_empty() || seen.is_some_and(|seen| seen.length == key.len()) {
        return Ok(false);
    }
    if seen.is_none() && nodes.len() >= MOST {
        warn!("{MOST} nodes changed their key; {node_id}'s change is not remembered");
        return Ok(false);
    }
    Ok(true)
}

#[cfg(test)]
#[path = "tests/known_keys.rs"]
mod tests;
