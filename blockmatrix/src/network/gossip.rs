// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Gossip protocol for mesh coordination.
//!
//! Nodes periodically exchange state (membership, matrix position, available
//! assets) with a random subset of known peers. Each piece of state carries a
//! lamport-style version counter; only newer versions propagate.
//!
//! Transport: messages are serialized as JSON and sent over STOQ streams.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{debug, info};

use crate::matrix::coordinate::MatrixCoordinate;

/// Maximum number of peers to gossip to per round.
const GOSSIP_FANOUT: usize = 3;

/// Gossip round interval in seconds.
const GOSSIP_INTERVAL_SECS: u64 = 15;

/// So many nodes are known by gossip. Peers tell of nodes nobody has checked, so there must be an
/// end to it.
const MOST_NODES: usize = 4096;

/// The longest text, and the longest list, in an entry.
const LONGEST: usize = 100;

/// How far a peer's clock may be ahead. An entry from the future would never grow old.
const AHEAD_SECS: u64 = 60;

/// A versioned piece of node state shared via gossip.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GossipEntry {
    /// Node ID that owns this state
    pub node_id: String,
    /// Lamport version counter (monotonically increasing)
    pub version: u64,
    /// Matrix coordinate of the node
    pub coordinate: MatrixCoordinate,
    /// STOQ port
    pub stoq_port: u16,
    /// Available asset IDs on this node
    pub available_assets: Vec<String>,
    /// Privacy mode (serialized string)
    pub privacy_mode: String,
    /// Unix timestamp of last update
    pub updated_at: u64,
}

impl GossipEntry {
    fn is_plausible(&self, now: u64) -> bool {
        let short = |text: &String| text.len() <= LONGEST;
        self.updated_at <= now.saturating_add(AHEAD_SECS)
            && short(&self.node_id)
            && short(&self.privacy_mode)
            && self.available_assets.len() <= LONGEST
            && self.available_assets.iter().all(short)
    }
}

/// Gossip message exchanged between peers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GossipMessage {
    /// Sender node ID
    pub sender: String,
    /// Entries the sender knows about
    pub entries: Vec<GossipEntry>,
}

/// Gossip state for a single node.
#[derive(Debug, Clone)]
pub struct GossipState {
    /// All known node states, keyed by node ID
    pub entries: HashMap<String, GossipEntry>,
    /// Local node ID
    pub local_node_id: String,
    /// Current local version counter
    pub local_version: u64,
}

impl GossipState {
    /// Create initial gossip state for this node.
    pub fn new(
        node_id: String,
        coordinate: MatrixCoordinate,
        stoq_port: u16,
        privacy_mode: String,
    ) -> Self {
        let entry = GossipEntry {
            node_id: node_id.clone(),
            version: 1,
            coordinate,
            stoq_port,
            available_assets: Vec::new(),
            privacy_mode,
            updated_at: current_timestamp(),
        };

        let mut entries = HashMap::new();
        entries.insert(node_id.clone(), entry);

        Self {
            entries,
            local_node_id: node_id,
            local_version: 1,
        }
    }

    /// Update the local node's entry (increments version).
    pub fn update_local(&mut self, coordinate: MatrixCoordinate, available_assets: Vec<String>) {
        self.local_version += 1;

        if let Some(entry) = self.entries.get_mut(&self.local_node_id) {
            entry.version = self.local_version;
            entry.coordinate = coordinate;
            entry.available_assets = available_assets;
            entry.updated_at = current_timestamp();
        }
    }

    /// Merge incoming gossip entries (only if newer).
    ///
    /// Returns the number of entries that were updated.
    pub fn merge(&mut self, incoming: &[GossipEntry]) -> usize {
        let mut updated = 0;
        let now = current_timestamp();

        // Nobody else knows better what this node is.
        let others = incoming.iter().filter(|e| e.node_id != self.local_node_id);
        let heard: Vec<_> = others.filter(|entry| entry.is_plausible(now)).collect();
        for entry in heard {
            let dominated = match self.entries.get(&entry.node_id) {
                Some(existing) => entry.version > existing.version,
                None => self.entries.len() < MOST_NODES,
            };

            if dominated {
                self.entries.insert(entry.node_id.clone(), entry.clone());
                updated += 1;
            }
        }

        updated
    }

    /// Build a gossip message containing all known entries.
    pub fn build_message(&self) -> GossipMessage {
        GossipMessage {
            sender: self.local_node_id.clone(),
            entries: self.entries.values().cloned().collect(),
        }
    }

    /// Get all known node IDs except the local node.
    pub fn remote_node_ids(&self) -> Vec<String> {
        self.entries
            .keys()
            .filter(|id| *id != &self.local_node_id)
            .cloned()
            .collect()
    }

    /// Remove entries older than `max_age_secs`.
    pub fn prune_stale(&mut self, max_age_secs: u64) {
        let cutoff = current_timestamp().saturating_sub(max_age_secs);
        self.entries
            .retain(|id, entry| *id == self.local_node_id || entry.updated_at >= cutoff);
    }
}

/// Gossip protocol manager.
///
/// Maintains local gossip state and provides methods for building/processing
/// gossip messages. The actual network I/O is delegated to the caller
/// (typically `NetworkManager`) so the gossip logic is testable without
/// real connections.
pub struct GossipProtocol {
    /// Shared gossip state
    state: Arc<RwLock<GossipState>>,
    /// Whether the gossip loop is running
    running: Arc<RwLock<bool>>,
}

impl GossipProtocol {
    /// Create a new gossip protocol instance.
    pub fn new(
        node_id: String,
        coordinate: MatrixCoordinate,
        stoq_port: u16,
        privacy_mode: String,
    ) -> Self {
        let state = GossipState::new(node_id, coordinate, stoq_port, privacy_mode);
        Self {
            state: Arc::new(RwLock::new(state)),
            running: Arc::new(RwLock::new(false)),
        }
    }

    /// Get shared state reference.
    pub fn state(&self) -> Arc<RwLock<GossipState>> {
        self.state.clone()
    }

    /// Mark the gossip loop as running.
    pub async fn start(&self) {
        *self.running.write().await = true;
        info!("Gossip protocol started");
    }

    /// Stop the gossip loop.
    pub async fn stop(&self) {
        *self.running.write().await = false;
        info!("Gossip protocol stopped");
    }

    /// Check if gossip is running.
    pub async fn is_running(&self) -> bool {
        *self.running.read().await
    }

    /// Build a gossip message to send to peers.
    pub async fn build_outgoing_message(&self) -> GossipMessage {
        self.state.read().await.build_message()
    }

    /// Process an incoming gossip message.
    ///
    /// Returns the number of entries that were updated.
    pub async fn process_incoming(&self, message: GossipMessage) -> usize {
        let mut state = self.state.write().await;
        let updated = state.merge(&message.entries);

        if updated > 0 {
            debug!(
                "Gossip: merged {} new/updated entries from {}",
                updated, message.sender
            );
        }

        updated
    }

    /// Update local state (coordinate and assets).
    pub async fn update_local(&self, coordinate: MatrixCoordinate, available_assets: Vec<String>) {
        self.state
            .write()
            .await
            .update_local(coordinate, available_assets);
    }

    /// Get all known peers (excluding local node).
    pub async fn known_peers(&self) -> Vec<GossipEntry> {
        let state = self.state.read().await;
        state
            .entries
            .values()
            .filter(|e| e.node_id != state.local_node_id)
            .cloned()
            .collect()
    }

    /// Get known peer count (excluding local node).
    pub async fn peer_count(&self) -> usize {
        let state = self.state.read().await;
        state.entries.len().saturating_sub(1)
    }

    /// Select random peers for gossip fanout.
    pub async fn select_gossip_targets(&self) -> Vec<String> {
        let state = self.state.read().await;
        let remote_ids = state.remote_node_ids();

        if remote_ids.len() <= GOSSIP_FANOUT {
            return remote_ids;
        }

        // Random selection without replacement
        use rand::seq::SliceRandom;
        let mut rng = rand::thread_rng();
        let mut selected = remote_ids;
        selected.shuffle(&mut rng);
        selected.truncate(GOSSIP_FANOUT);
        selected
    }

    /// Remove stale entries.
    pub async fn prune_stale(&self, max_age_secs: u64) {
        self.state.write().await.prune_stale(max_age_secs);
    }

    /// Get the gossip interval.
    pub fn gossip_interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(GOSSIP_INTERVAL_SECS)
    }

    /// Get the fanout count.
    pub fn fanout(&self) -> usize {
        GOSSIP_FANOUT
    }
}

fn current_timestamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
#[path = "tests/gossip.rs"]
mod tests;
