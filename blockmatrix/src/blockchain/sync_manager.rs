// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Blockchain synchronization manager for Device and Network scopes
//!
//! Coordinates synchronization between a node's local Device chain and
//! any Network scope chains it participates in. A node ALWAYS has a Device
//! chain (starts on boot). It can OPTIONALLY join one or more Network
//! scope chains by syncing with other participating nodes.
//!
//! PrivacyMode controls WHO can participate in a network.
//! BlockchainScope controls WHETHER chains synchronize.
//!
//! Wire-level message types and the snapshot-based block provider live in
//! the sibling `sync_protocol` module.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use tracing::{debug, info};

use crate::bootstrap::PrivacyMode;
use hypermesh_lib::{BlockchainScope, NetworkId};

// Re-export extracted types so the public API is unchanged.
pub use super::sync_protocol::{
    NodeBlockchainBlockProvider, PropagationStrategyConfig, SyncMessage,
};

mod messages;

/// Provides block data to the SyncManager for responding to sync requests.
///
/// Implementations query the local blockchain (e.g. `NodeBlockchain`) and
/// return block hashes for the requested height range.  The trait is
/// intentionally synchronous -- callers are expected to pre-load data or
/// use interior async (e.g. `block_on`) when bridging from async contexts.
pub trait BlockProvider: Send + Sync {
    /// Return up to `max_blocks` block hashes starting at `from_height`.
    ///
    /// The second element of the tuple is the provider's current chain height.
    fn get_block_hashes(&self, from_height: u64, max_blocks: u32) -> (Vec<String>, u64);

    /// Return the FULL genesis block (index 0), when this provider has it.
    ///
    /// S3.0/B3: `handle_genesis_request` used to answer a `GenesisRequest` with
    /// a hash string stuffed into a field named `genesis_block_json`, because
    /// the provider exposed hashes only. A peer cannot adopt a hash. Providers
    /// that hold real blocks override this; hash-only providers keep the
    /// default `None` and the handler declines to answer rather than replying
    /// with something that merely looks like a genesis block.
    fn get_genesis_block(&self) -> Option<super::block::Block> {
        None
    }
}

/// Receives notifications when the SyncManager transitions a network to
/// `Synchronized` state.  This enables downstream components (e.g. the
/// `BlockPropagator`) to act on newly-synced blocks.
pub trait SyncObserver: Send {
    /// Called when `network_id` reaches `Synchronized` state at `block_height`.
    fn on_sync_complete(&self, network_id: &str, block_height: u64);
}

/// Manages blockchain synchronization between Device and Network scopes.
///
/// Each node has exactly one Device chain (always present, created at boot).
/// The SyncManager tracks zero or more Network memberships and coordinates
/// synchronization state for each.
pub struct SyncManager {
    /// Identifier for this node's device chain
    device_chain_id: String,
    /// Network chains this node participates in (keyed by canonical [`NetworkId`]).
    ///
    /// Callers still address networks by their wire string; every method maps
    /// that string to a `NetworkId` via [`NetworkId::from_wire_str`] before
    /// touching the map, and each membership retains the original wire label so
    /// sync messages echo byte-identical `network_id` strings.
    network_memberships: HashMap<NetworkId, NetworkMembership>,
    /// Sync state per network, keyed by canonical [`NetworkId`].
    sync_states: HashMap<NetworkId, SyncState>,
    /// Configuration
    config: SyncConfig,
    /// Optional observer notified on sync completion
    observer: Option<Box<dyn SyncObserver>>,
    /// S3.0/B3: verified genesis block per network, recorded on receipt of a
    /// `GenesisResponse`. Non-destructive: the device chain is untouched.
    /// Keyed by canonical [`NetworkId`].
    network_genesis: HashMap<NetworkId, super::block::Block>,
    /// Phase I.1: when `true`, [`Self::generate_sync_request`] emits
    /// [`SyncMessage::HeaderRequest`] instead of [`SyncMessage::Request`].
    ///
    /// Header-only sync is opt-in for low-bandwidth peers (the
    /// substrate for Phase K's light/thin-client tier). Headers carry
    /// `index`, `hash`, `prev_hash`, `entries_hash`, `entry_count`,
    /// and a derived timestamp via the state proof (when the full
    /// header is materialized server-side). The receiver verifies
    /// `prev_hash` chains correctly and only fetches full blocks via
    /// [`SyncMessage::BlockRequest`] when state-proof verification is
    /// required.
    ///
    /// Default `false` — preserves byte-compatible behaviour with
    /// pre-I.1 deployments.
    prefer_headers_mode: bool,
    /// Phase I.1: counter for `headers_only_sync_count` metric. Incremented
    /// every time the SyncManager produces a `HeaderRequest` (i.e.
    /// when `prefer_headers_mode` is on AND a sync is needed).
    /// Exposed via [`Self::headers_only_sync_count`].
    headers_only_sync_count: u64,
}

/// Represents membership in a Network scope chain
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkMembership {
    /// Canonical identifier for this network.
    pub network_id: NetworkId,
    /// The wire/JSON label this network was joined under (the CLI free-form id
    /// or a domain's derived hex). Retained so `network_id` fields echoed onto
    /// the wire stay byte-identical — this is the network's JSON-wire-boundary
    /// representation, not a second identity type.
    pub network_label: String,
    /// Always `Network` for memberships (Device is implicit)
    pub scope: BlockchainScope,
    /// Privacy mode controlling participation rules
    pub privacy_mode: PrivacyMode,
    /// Timestamp (unix seconds) when this node joined the network
    pub joined_at: u64,
    /// Timestamp of the last successful sync, if any
    pub last_sync: Option<u64>,
    /// The outer network this membership nests inside, if any.
    ///
    /// `None` for a top-level / operator-declared network — it has no outer
    /// boundary. `Some(parent)` for a nested sub-network, resolved by walking
    /// the parent chain — the same nesting model DNS domains use
    /// (`dns/domain.rs`), one primitive at every scale.
    pub parent_network_id: Option<NetworkId>,
}

/// Tracks the synchronization state for a specific network
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SyncState {
    /// Not syncing -- Device scope only
    Disconnected,
    /// Searching for peers in the network
    Discovering,
    /// Actively syncing chain state with network peers
    Syncing {
        /// Progress as a fraction (0.0 to 1.0)
        progress: f64,
        /// Number of peers currently syncing with
        peer_count: usize,
    },
    /// Fully synchronized with the network
    Synchronized {
        /// Height of the last synced block
        last_block_height: u64,
    },
    /// Sync failed, can be retried
    Failed {
        /// Human-readable failure reason
        reason: String,
    },
}

/// Configuration for the sync manager
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncConfig {
    /// Maximum simultaneous network memberships
    pub max_networks: usize,
    /// Milliseconds between sync checks
    pub sync_interval_ms: u64,
    /// Maximum blocks behind before forcing a full sync
    pub max_block_lag: u64,
    /// Propagation strategy for block announcements
    pub propagation_strategy: PropagationStrategyConfig,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            max_networks: 8,
            sync_interval_ms: 5_000,
            max_block_lag: 100,
            propagation_strategy: PropagationStrategyConfig::Broadcast,
        }
    }
}

impl SyncManager {
    /// Create a new sync manager for the given device chain
    pub fn new(device_chain_id: String, config: SyncConfig) -> Self {
        info!(
            device_chain = %device_chain_id,
            max_networks = config.max_networks,
            "SyncManager created"
        );

        Self {
            device_chain_id,
            network_memberships: HashMap::new(),
            sync_states: HashMap::new(),
            config,
            observer: None,
            network_genesis: HashMap::new(),
            prefer_headers_mode: false,
            headers_only_sync_count: 0,
        }
    }

    /// Phase I.1: enable or disable header-only sync mode.
    ///
    /// When enabled, [`Self::generate_sync_request`] returns
    /// [`SyncMessage::HeaderRequest`] instead of
    /// [`SyncMessage::Request`]. The dispatcher routes these to the
    /// header handler which returns [`SyncMessage::HeaderResponse`]
    /// carrying [`super::block::BlockHeader`] structs.
    pub fn set_prefer_headers_mode(&mut self, enabled: bool) {
        self.prefer_headers_mode = enabled;
        info!(prefer_headers = enabled, "Header-only sync mode toggled");
    }

    /// Read the current header-only sync flag.
    pub fn prefer_headers_mode(&self) -> bool {
        self.prefer_headers_mode
    }

    /// Phase I.1: cumulative count of header-only sync requests
    /// generated by this SyncManager. Useful for observability /
    /// alerting on light-client wide adoption.
    pub fn headers_only_sync_count(&self) -> u64 {
        self.headers_only_sync_count
    }

    /// Register an observer that will be notified on sync completion.
    pub fn set_observer(&mut self, observer: Box<dyn SyncObserver>) {
        self.observer = Some(observer);
    }

    /// Get the device chain identifier
    pub fn device_chain_id(&self) -> &str {
        &self.device_chain_id
    }

    /// Get the sync configuration
    pub fn config(&self) -> &SyncConfig {
        &self.config
    }

    /// Join a Network scope chain as a **top-level network** — an
    /// operator-declared boundary with no outer network (`parent_network_id =
    /// None`).
    pub fn join_network(
        &mut self,
        network_id: String,
        privacy_mode: PrivacyMode,
        now_unix_secs: u64,
    ) -> Result<(), String> {
        self.join_network_nested(network_id, privacy_mode, None, now_unix_secs)
    }

    /// Join a Network scope chain, optionally nested under `parent_network_id`.
    /// A `Some(parent)` membership is a nested sub-network — resolvable by
    /// walking the parent chain. `None` is a top-level boundary.
    pub fn join_network_nested(
        &mut self,
        network_id: String,
        privacy_mode: PrivacyMode,
        parent_network_id: Option<NetworkId>,
        now_unix_secs: u64,
    ) -> Result<(), String> {
        let key = NetworkId::from_wire_str(&network_id);
        if self.network_memberships.contains_key(&key) {
            return Err(format!("Already a member of network {network_id}"));
        }

        if self.network_memberships.len() >= self.config.max_networks {
            return Err(format!(
                "Maximum network memberships ({}) reached",
                self.config.max_networks
            ));
        }

        let membership = NetworkMembership {
            network_id: key,
            network_label: network_id.clone(),
            scope: BlockchainScope::Network,
            privacy_mode,
            joined_at: now_unix_secs,
            last_sync: None,
            parent_network_id,
        };

        info!(
            network = %network_id,
            privacy = %privacy_mode,
            nested = parent_network_id.is_some(),
            "Joined network"
        );

        self.network_memberships.insert(key, membership);
        self.sync_states.insert(key, SyncState::Discovering);

        Ok(())
    }

    /// S3.0/B3: record a VERIFIED foreign genesis block for `network_id`.
    ///
    /// NON-DESTRUCTIVE by construction. This does not touch the device chain —
    /// it records "this is the genesis the network `network_id` is rooted at"
    /// alongside the membership, which is what a joiner needs in order to
    /// recognise that network's chain later. The destructive
    /// `NodeBlockchain::adopt_genesis` (which clears the local chain) is
    /// deliberately NOT called from here; a container that holds the device
    /// chain and adopted network chains side by side is S3.4's job.
    ///
    /// The caller is responsible for having verified the block first (index 0,
    /// `is_genesis`, `verify_hash`); this method re-checks those invariants
    /// because a recorded root that fails them is worse than none.
    pub fn record_network_genesis(
        &mut self,
        network_id: &str,
        genesis: super::block::Block,
    ) -> Result<(), String> {
        let key = NetworkId::from_wire_str(network_id);
        if !genesis.is_genesis() {
            return Err(format!(
                "Refusing genesis for {network_id}: index {} / previous_hash {} is not a genesis",
                genesis.index,
                hypermesh_lib::shorten(&genesis.previous_hash, 16),
            ));
        }
        if !genesis.verify_hash() {
            return Err(format!(
                "Refusing genesis for {network_id}: hash verification failed",
            ));
        }

        if let Some(existing) = self.network_genesis.get(&key) {
            if existing.hash != genesis.hash {
                return Err(format!(
                    "Refusing genesis for {network_id}: conflicts with the already-recorded \
                     root {} (a network has exactly one genesis)",
                    hypermesh_lib::shorten(&existing.hash, 16),
                ));
            }
            return Ok(());
        }

        info!(
            network = %network_id,
            genesis = %hypermesh_lib::shorten(&genesis.hash, 16),
            "Recorded verified network genesis (non-destructive)",
        );
        self.network_genesis.insert(key, genesis);
        Ok(())
    }

    /// The verified genesis block recorded for `network_id`, if any.
    pub fn network_genesis(&self, network_id: &str) -> Option<&super::block::Block> {
        self.network_genesis
            .get(&NetworkId::from_wire_str(network_id))
    }

    /// Leave a Network scope chain
    pub fn leave_network(&mut self, network_id: &str) -> Result<(), String> {
        let key = NetworkId::from_wire_str(network_id);
        if self.network_memberships.remove(&key).is_none() {
            return Err(format!("Not a member of network {network_id}"));
        }

        self.sync_states.remove(&key);
        info!(network = %network_id, "Left network");

        Ok(())
    }

    /// Get the current sync state for a network
    pub fn sync_state(&self, network_id: &str) -> Option<&SyncState> {
        self.sync_states.get(&NetworkId::from_wire_str(network_id))
    }

    /// Get all active network memberships
    pub fn active_networks(&self) -> Vec<&NetworkMembership> {
        self.network_memberships.values().collect()
    }

    /// Get the count of active network memberships
    pub fn active_network_count(&self) -> usize {
        self.network_memberships.len()
    }

    /// The privacy mode this node joined a given network under, if it is a
    /// member. `None` when the node is not a member of `network_id` (e.g. a
    /// reflector heartbeat arrives for a network we do not participate in), in
    /// which case callers fall back to the transport default.
    pub fn network_privacy_mode(&self, network_id: &str) -> Option<PrivacyMode> {
        self.network_memberships
            .get(&NetworkId::from_wire_str(network_id))
            .map(|m| m.privacy_mode)
    }

    /// Check if the node is a member of a specific network
    pub fn is_member(&self, network_id: &str) -> bool {
        self.network_memberships
            .contains_key(&NetworkId::from_wire_str(network_id))
    }

    /// Update the sync state for a network
    pub fn update_sync_state(&mut self, network_id: &str, state: SyncState) -> Result<(), String> {
        let key = NetworkId::from_wire_str(network_id);
        if !self.network_memberships.contains_key(&key) {
            return Err(format!("Not a member of network {network_id}"));
        }

        debug!(
            network = %network_id,
            state = ?state,
            "Sync state updated"
        );

        self.sync_states.insert(key, state);

        Ok(())
    }

    /// Record a successful sync timestamp for a network
    pub fn record_sync(&mut self, network_id: &str, now_unix_secs: u64) {
        if let Some(membership) = self
            .network_memberships
            .get_mut(&NetworkId::from_wire_str(network_id))
        {
            membership.last_sync = Some(now_unix_secs);
        }
    }
}

#[cfg(test)]
#[path = "tests/sync_manager.rs"]
mod tests;
