// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What peers asked this node for, told to ngauge.
//!
//! Every 10 seconds the requests that came in since the last time go into
//! `SwarmAnalytics`, each under the network it was made in and at the place its
//! sender has by the measured round-trip time.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hypermesh_lib::{MatrixPosition, NetworkId, NodeId};
use ngauge::SwarmAnalytics;
use tracing::debug;

use super::ReplicationService;
use crate::blockchain::sync_manager::SyncManager;
use crate::network::peer_auth::demand::NewDemand;
use crate::network::{NetworkManager, SwarmDemandTracker};

const INTERVAL: Duration = Duration::from_secs(10);

/// Start the feed. It ends with the node.
pub(super) fn spawn(svc: &ReplicationService) {
    let feed = Feed {
        tracker: svc.swarm_demand_tracker.clone(),
        analytics: svc.ngauge_analytics.clone(),
        network: svc.network.clone(),
        sync_manager: svc.sync_manager.clone(),
        here: MatrixPosition {
            x: svc.coord.x as f64,
            y: svc.coord.y as f64,
            z: svc.coord.z as f64,
        },
    };
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(INTERVAL).await;
            feed.round().await;
        }
    });
    tracing::info!("Demand feed started (every {} s)", INTERVAL.as_secs());
}

struct Feed {
    tracker: Arc<SwarmDemandTracker>,
    analytics: Arc<Mutex<SwarmAnalytics>>,
    network: Arc<NetworkManager>,
    sync_manager: Arc<tokio::sync::Mutex<SyncManager>>,
    /// This node's own cell: the place of a sender whose distance is not measured yet.
    here: MatrixPosition,
}

impl Feed {
    async fn round(&self) {
        let mut demand = Vec::new();
        for network in super::joined_networks(&self.sync_manager).await {
            let new = self.tracker.take_new_in_network(network).await;
            demand.extend(new.into_iter().map(|new| (network, new)));
        }
        if demand.is_empty() {
            return;
        }
        let connected = self.network.get_connected_nodes().await;
        let locality = crate::network::locality::provider_from_nodes(&connected);
        let place = |id: &str| {
            (
                id.to_string(),
                locality.coordinate_for(id).unwrap_or(self.here),
            )
        };
        let places = demand
            .iter()
            .map(|(_, new)| place(&new.requester_id))
            .collect();
        // The lock is never held while something is awaited.
        match self.analytics.lock() {
            Ok(mut analytics) => record(&mut analytics, &demand, &places),
            Err(e) => debug!("demand feed: analytics lock poisoned: {e}"),
        }
    }
}

fn record(
    analytics: &mut SwarmAnalytics,
    demand: &[(NetworkId, NewDemand)],
    places: &HashMap<String, MatrixPosition>,
) {
    for (network, new) in demand {
        let Some(place) = places.get(&new.requester_id) else {
            continue;
        };
        analytics.record_requests_in_network(
            *network,
            new.shard_id,
            NodeId::from_public_key(new.requester_id.as_bytes()),
            (*place, new.last_request_us),
            new.requests,
        );
    }
}

#[cfg(test)]
#[path = "tests/feed.rs"]
mod tests;
