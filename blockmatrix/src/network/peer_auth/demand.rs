use std::collections::HashMap;

/// Tracks shard fetch demand from network peers.
///
/// Records which shards are being requested and by whom, providing
/// the data needed for ngauge's `SwarmAnalytics` to make replication
/// and dispersion decisions.
pub struct SwarmDemandTracker {
    /// Per-shard request counts and last-access timestamps, keyed by
    /// `(network, shard)`. With a single default network, every key's network
    /// is [`hypermesh_lib::DEFAULT_NETWORK`] and behavior is identical to the
    /// flat map.
    entries: tokio::sync::Mutex<
        HashMap<(hypermesh_lib::NetworkId, hypermesh_lib::ContentHash), DemandEntry>,
    >,
}

/// A single shard's demand record.
#[derive(Debug, Clone)]
pub struct DemandEntry {
    /// Total number of fetch requests for this shard.
    pub request_count: u64,
    /// Unix microsecond timestamp of last fetch request.
    pub last_request_us: u64,
    /// Node IDs of requesters (deduplicated for unique consumer count).
    pub requester_ids: std::collections::HashSet<String>,
    /// How often each node asked since `take_new_in_network` was last called.
    new: HashMap<String, u64>,
}

/// What one node asked for since it was last looked at.
pub struct NewDemand {
    pub shard_id: hypermesh_lib::ContentHash,
    pub requester_id: String,
    pub requests: u64,
    /// Unix microsecond timestamp of the last request for this shard, by anyone.
    pub last_request_us: u64,
}

impl SwarmDemandTracker {
    /// Create a new empty demand tracker.
    pub fn new() -> Self {
        Self {
            entries: tokio::sync::Mutex::new(HashMap::new()),
        }
    }

    /// Record a fetch request for a shard within a specific network.
    pub async fn record_fetch_in_network(
        &self,
        network_id: hypermesh_lib::NetworkId,
        shard_id: hypermesh_lib::ContentHash,
        requester_node_id: &str,
    ) {
        let now_us = chrono::Utc::now().timestamp_micros() as u64;
        let mut entries = self.entries.lock().await;
        record_fetch_locked(
            &mut entries,
            network_id,
            shard_id,
            requester_node_id,
            now_us,
        );
    }

    /// The sole fetch commit order: tracker mutex, then one current auth row.
    /// The row's own canonical network is used without a second lookup/fallback.
    pub(crate) async fn commit_authorized_fetch(
        &self,
        peers: &super::AuthenticatedPeers,
        node_id: &str,
        connection_id: &str,
        our_network_id: &str,
        shard_id: hypermesh_lib::ContentHash,
    ) -> bool {
        let mut entries = self.entries.lock().await;
        let peers = peers.read().await;
        let Some(peer) = peers.get(node_id) else {
            return false;
        };
        let Some(network_id) = super::shard_demand_network(peer, connection_id, our_network_id)
        else {
            return false;
        };
        let now_us = chrono::Utc::now().timestamp_micros() as u64;
        record_fetch_locked(&mut entries, network_id, shard_id, node_id, now_us);
        true
    }

    /// Get a snapshot of all demand entries across every network, flattened to
    /// `shard -> entry`. Retained for network-agnostic consumers
    /// (`NGaugeBridge::metrics_to_transmit`); the feed uses
    /// [`take_new_in_network`](Self::take_new_in_network) instead.
    pub async fn snapshot(&self) -> HashMap<hypermesh_lib::ContentHash, DemandEntry> {
        self.entries
            .lock()
            .await
            .iter()
            .map(|((_network, shard), entry)| (*shard, entry.clone()))
            .collect()
    }

    /// The requests in one network that no earlier call has given: each request is counted once.
    pub async fn take_new_in_network(
        &self,
        network_id: hypermesh_lib::NetworkId,
    ) -> Vec<NewDemand> {
        let mut entries = self.entries.lock().await;
        let in_network = entries.iter_mut().filter(|((n, _), _)| *n == network_id);
        in_network
            .flat_map(|((_, shard_id), entry)| {
                let (shard_id, last_request_us) = (*shard_id, entry.last_request_us);
                let new = std::mem::take(&mut entry.new).into_iter();
                new.map(move |(requester_id, requests)| NewDemand {
                    shard_id,
                    requester_id,
                    requests,
                    last_request_us,
                })
            })
            .collect()
    }

    /// Get demand entry for a specific shard within a network.
    pub async fn get_in_network(
        &self,
        network_id: hypermesh_lib::NetworkId,
        shard_id: &hypermesh_lib::ContentHash,
    ) -> Option<DemandEntry> {
        self.entries
            .lock()
            .await
            .get(&(network_id, *shard_id))
            .cloned()
    }
}

impl Default for SwarmDemandTracker {
    fn default() -> Self {
        Self::new()
    }
}

/// Test-only ergonomic wrappers keyed on [`hypermesh_lib::DEFAULT_NETWORK`].
///
/// Production code MUST name the network explicitly via the `*_in_network`
/// methods so demand cannot silently flatten to the default network. These
/// `#[cfg(test)]` helpers keep the single-network test suite terse.
#[cfg(test)]
impl SwarmDemandTracker {
    pub(crate) async fn record_fetch(
        &self,
        shard_id: hypermesh_lib::ContentHash,
        requester_node_id: &str,
    ) {
        self.record_fetch_in_network(hypermesh_lib::DEFAULT_NETWORK, shard_id, requester_node_id)
            .await;
    }

    /// All that is known of one network, without taking anything.
    pub(crate) async fn snapshot_in_network(
        &self,
        network_id: hypermesh_lib::NetworkId,
    ) -> HashMap<hypermesh_lib::ContentHash, DemandEntry> {
        let entries = self.entries.lock().await;
        let in_network = entries.iter().filter(|((n, _), _)| *n == network_id);
        in_network
            .map(|((_, shard), entry)| (*shard, entry.clone()))
            .collect()
    }

    pub(crate) async fn get(&self, shard_id: &hypermesh_lib::ContentHash) -> Option<DemandEntry> {
        self.get_in_network(hypermesh_lib::DEFAULT_NETWORK, shard_id)
            .await
    }
}

fn record_fetch_locked(
    entries: &mut HashMap<(hypermesh_lib::NetworkId, hypermesh_lib::ContentHash), DemandEntry>,
    network_id: hypermesh_lib::NetworkId,
    shard_id: hypermesh_lib::ContentHash,
    requester_node_id: &str,
    now_us: u64,
) {
    let entry = entries
        .entry((network_id, shard_id))
        .or_insert_with(|| DemandEntry {
            request_count: 0,
            last_request_us: 0,
            requester_ids: std::collections::HashSet::new(),
            new: HashMap::new(),
        });
    entry.request_count += 1;
    entry.last_request_us = now_us;
    entry.requester_ids.insert(requester_node_id.to_string());
    *entry.new.entry(requester_node_id.to_string()).or_default() += 1;
}
