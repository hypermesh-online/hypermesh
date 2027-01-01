// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The replication poll: copies of the shards that are asked for most.
//!
//! Every 30 seconds, ask ngauge which shards need more replicas and proactively
//! fetch additional copies from known providers via `TAG_SHARD_FETCH`, closing
//! the consumer-becomes-provider loop. Each network the node has joined is
//! looked at by itself.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hypermesh_lib::{MatrixPosition, NetworkId};
use ngauge::{
    DmsDriver, MirrorExecutor, ReflectExecutor, ReplicaCandidate, ReplicationConfig,
    ReplicationSignal, ReplicationTrigger, ShardCandidates, SwarmAnalytics,
};
use tracing::{debug, info};

use super::{ReplicationService, StoqDmsExecutor};
use crate::blockchain::sync_manager::SyncManager;
use crate::network::shard_store::ShardStore;
use crate::network::swarm_provider::ShardLocationIndex;
use crate::network::NetworkManager;

const INTERVAL: Duration = Duration::from_secs(30);

/// Less urgent shards wait.
const URGENT: f32 = 0.5;

/// Start the poll. It ends with the node.
pub(super) fn spawn(svc: &ReplicationService) {
    let poll = Poll::new(svc);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(INTERVAL);
        // The first tick comes at once; the network needs time to come up.
        interval.tick().await;
        loop {
            interval.tick().await;
            poll.round().await;
        }
    });
    info!("Replication poll started (every {} s)", INTERVAL.as_secs());
}

struct Poll {
    analytics: Arc<Mutex<SwarmAnalytics>>,
    index: Arc<ShardLocationIndex>,
    held: Arc<ShardStore>,
    network: Arc<NetworkManager>,
    sync_manager: Arc<tokio::sync::Mutex<SyncManager>>,
    node_id: String,
    /// ngauge decides; this fetches, registers the provider and counts the copies.
    executor: StoqDmsExecutor,
}

impl Poll {
    fn new(svc: &ReplicationService) -> Self {
        Self {
            analytics: svc.ngauge_analytics.clone(),
            index: svc.shard_location_index.clone(),
            held: svc.shard_store.clone(),
            network: svc.network.clone(),
            sync_manager: svc.sync_manager.clone(),
            node_id: svc.node_id.clone(),
            executor: StoqDmsExecutor::new(
                svc.shard_transport.clone(),
                svc.shard_store.clone(),
                svc.shard_location_index.clone(),
                svc.node_id.clone(),
                svc.ngauge_analytics.clone(),
            ),
        }
    }

    async fn round(&self) {
        // Peers that have gone are no longer handed out as providers.
        let reclaimed = self.index.cleanup_expired().await;
        if reclaimed > 0 {
            debug!("replication-poll: reclaimed {reclaimed} expired provider hint(s)");
        }
        let networks = super::joined_networks(&self.sync_manager).await;
        if networks.is_empty() {
            return;
        }
        let positions = self.peer_positions().await;
        for network in networks {
            self.replicate(network, &positions).await;
        }
    }

    /// Where the connected peers are: by the measured round-trip time, or by the peer's matrix
    /// cell while there is no measurement.
    async fn peer_positions(&self) -> HashMap<String, MatrixPosition> {
        let connected = self.network.get_connected_nodes().await;
        let locality = crate::network::locality::provider_from_nodes(&connected);
        connected
            .into_iter()
            .map(|node| {
                let cell = MatrixPosition {
                    x: node.coordinate.x as f64,
                    y: node.coordinate.y as f64,
                    z: node.coordinate.z as f64,
                };
                let position = locality.coordinate_for(&node.node_id).unwrap_or(cell);
                (node.node_id, position)
            })
            .collect()
    }

    async fn replicate(&self, network: NetworkId, positions: &HashMap<String, MatrixPosition>) {
        let trigger = ReplicationTrigger::new(ReplicationConfig::default());
        let Some(signals) = self.ask(|swarm| trigger.check_in_network(swarm, network)) else {
            return;
        };
        let mut candidates = Vec::new();
        for signal in signals
            .iter()
            .filter(|signal| signal.urgency > URGENT.into())
        {
            candidates.extend(self.candidates(network, signal, positions).await);
        }
        if candidates.is_empty() {
            return;
        }
        let plan = self.ask(|swarm| DmsDriver::plan(swarm, network, &candidates, URGENT));
        if let Some(plan) = plan {
            self.carry_out(plan).await;
        }
    }

    /// Ask ngauge. Its lock is never held while something is awaited.
    fn ask<T>(&self, question: impl FnOnce(&SwarmAnalytics) -> T) -> Option<T> {
        match self.analytics.lock() {
            Ok(swarm) => Some(question(&swarm)),
            Err(e) => {
                debug!("replication-poll: analytics lock poisoned: {e}");
                None
            }
        }
    }

    /// Who can give the shard a signal is about. None if this node has it: another copy here
    /// would add none to the network.
    async fn candidates(
        &self,
        network: NetworkId,
        signal: &ReplicationSignal,
        positions: &HashMap<String, MatrixPosition>,
    ) -> Option<ShardCandidates> {
        let shard_id = signal.shard_id;
        if self.held.has(&shard_id).await {
            return None;
        }
        let mut all_ids = self
            .index
            .get_providers_in_network(network, &shard_id)
            .await;
        all_ids.retain(|id| *id != self.node_id);
        if all_ids.is_empty() {
            let shard = hex::encode(&shard_id.0[..4]);
            debug!("replication-poll: no remote providers for shard {shard} yet");
            return None;
        }
        // The best placed is taken; those without a position are the last resort.
        let candidate = |id: &String| {
            let position = positions.get(id)?;
            Some(ReplicaCandidate::new(id.clone(), *position, 1.0))
        };
        Some(ShardCandidates {
            shard_id,
            positioned: all_ids.iter().filter_map(candidate).collect(),
            all_ids,
        })
    }

    async fn carry_out(&self, plan: ngauge::DmsPlan) {
        for action in &plan.mirror {
            match self.executor.fetch_and_register(action).await {
                Ok(replicas) => info!(
                    "replication-poll: fetched extra replica of {} from {} (urgency {:.2}, replicas now {replicas})",
                    hex::encode(&action.shard_id.0[..4]),
                    hypermesh_lib::shorten(&action.source.to_hex(), 8),
                    action.urgency,
                ),
                Err(e) => debug!("replication-poll: mirror fetch failed: {e}"),
            }
        }
        // Dormant until the chain-head observer plans any.
        for action in &plan.reflect {
            if let Err(e) = self.executor.announce(action).await {
                debug!("replication-poll: reflect announce failed: {e}");
            }
        }
    }
}
