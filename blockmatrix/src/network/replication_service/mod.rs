// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Replication / placement service — the intelligence-driven background loops
//! that keep hot shards replicated and steer where new replicas land.
//!
//! H3 feeds demand into the analytics every 10 s; E.2 polls them every 30 s and
//! fetches the replicas they ask for.
//!
//! The service takes every handle it needs as an explicit field on
//! [`ReplicationService`] (the analytics/index/transport inputs)
//! rather than reaching back into the connect command's locals — the transport
//! bring-up owns those `Arc`s and hands the SAME instances here, so lock scopes
//! and sharing semantics are unchanged.
//!
//! The whole module is gated behind the `intelligence` feature (the loops
//! consume ngauge's routing/swarm analytics surface); a no-intelligence build
//! compiles it out entirely.

use std::sync::{Arc, Mutex};

use hypermesh_lib::NetworkId;

use crate::blockchain::sync_manager::SyncManager;
use crate::blockchain::NodeBlockchain;
use crate::bootstrap::PrivacyMode;
use crate::matrix::coordinate::MatrixCoordinate;
use crate::network::consumer_provider::ConsumerProviderManager;
use crate::network::shard_store::ShardStore;
use crate::network::shard_transport::StoqShardTransport;
use crate::network::swarm_provider::ShardLocationIndex;
use crate::network::{NetworkManager, SwarmDemandTracker};

mod executor;
mod feed;
mod handoff;
mod poll;

pub use executor::StoqDmsExecutor;
pub use handoff::{
    shard_content, ChainHeadObserver, SwarmSeeder, VersionContent, VersionContentSource,
};

/// The handles the replication/placement loops operate over.
///
/// Every field is an `Arc` (or a `Copy` scalar) the transport bring-up already
/// holds; constructing this bundle and calling [`ReplicationService::spawn`]
/// hands those SAME instances to the loops. No new lock ordering is introduced —
/// each loop clones from these fields exactly as the inline code did.
pub struct ReplicationService {
    /// This node's matrix coordinate (used as the cold-start demand cell).
    pub coord: MatrixCoordinate,
    /// This node's id (skip-self guard when picking replication sources).
    pub node_id: String,
    /// Transport privacy mode carried for the loops' `NetworkType` selection.
    pub privacy_mode: PrivacyMode,
    /// Live per-shard demand snapshot source (H3 feed input).
    pub swarm_demand_tracker: Arc<SwarmDemandTracker>,
    /// Shared swarm analytics — the single source the loops read/write.
    pub ngauge_analytics: Arc<Mutex<ngauge::SwarmAnalytics>>,
    /// Live network manager — connected-peer/coordinate source.
    pub network: Arc<NetworkManager>,
    /// Sync manager — the source of the node's joined Network memberships. The
    /// loops key every `SwarmAnalytics` / `ShardLocationIndex` access on the
    /// node's joined network(s) rather than a hardcoded default, so writers and
    /// readers stay consistent. Under a single joined network every access uses
    /// that one canonical [`NetworkId`] (byte-identical to the pre-network path).
    pub sync_manager: Arc<tokio::sync::Mutex<SyncManager>>,
    /// Shared provider index (R12) — the E.2 loop reads providers and
    /// registers this node after a successful replica fetch.
    pub shard_location_index: Arc<ShardLocationIndex>,
    /// Shard transport used to pull extra replicas in the E.2 loop.
    pub shard_transport: Arc<StoqShardTransport>,
    /// The live per-node blockchain — the DMS handoff observer reads asset-chain
    /// heads (arriving via block propagation) from this, and ONLY this, to seed
    /// each version's on-chain `StoragePointer::Sharded` set. No catalog handle.
    pub blockchain: Arc<NodeBlockchain>,
    /// Local shard store — the handoff seeder registers this node as a provider
    /// only for on-chain shards it actually holds.
    pub shard_store: Arc<ShardStore>,
    /// Consumer-becomes-provider manager (R12) — carried so the seeder is whole
    /// for both handoff paths (the chain-shard-set path registers directly).
    pub consumer_provider: Arc<ConsumerProviderManager>,
}

impl ReplicationService {
    /// Spawn the three background loops.
    ///
    /// The feed and the handoff run on their own; starting the poll can fail.
    pub async fn spawn(self) -> anyhow::Result<()> {
        feed::spawn(&self);
        handoff::spawn(&self);
        poll::spawn(&self).await?;
        Ok(())
    }
}

/// Snapshot the node's joined Network memberships as canonical [`NetworkId`]s.
///
/// The loops call this once per tick (locking the sync manager briefly, then
/// dropping the guard before touching the analytics/index locks — no nested
/// lock ordering). An empty result means the node has joined no Network chain,
/// in which case the loops have nothing to replicate; under the normal
/// single-network bring-up this returns exactly the one network the node joined,
/// so every index access keys on that one canonical id.
pub(super) async fn joined_networks(
    sync_manager: &Arc<tokio::sync::Mutex<SyncManager>>,
) -> Vec<NetworkId> {
    sync_manager
        .lock()
        .await
        .active_networks()
        .iter()
        .map(|m| m.network_id)
        .collect()
}
