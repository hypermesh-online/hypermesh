//! Peer upkeep: routes, stale reflectors, heartbeats and metrics.
//!
//! Assets are synced by `network::asset_presenter`; no blocks change hands.
use super::*;
use blockmatrix::blockchain::node_chain::NodeBlockchain;
use blockmatrix::network::connected_peer_routes::{refresh_routes, ConnectedPeerRoutes};
use std::sync::Arc;
use tokio::sync::Mutex;

pub(crate) struct PeerUpkeep {
    pub(crate) reflector_pool: Arc<Mutex<ReflectorPool>>,
    pub(crate) blockchain: Arc<NodeBlockchain>,
    pub(crate) network: Arc<NetworkManager>,
    pub(crate) peer_coords: ConnectedPeerRoutes,
    pub(crate) network_id: String,
    pub(crate) is_reflector: bool,
    pub(crate) shard_store: Arc<ShardStore>,
}

impl PeerUpkeep {
    pub(super) async fn run(self, metrics_node_id: String) {
        let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(5));
        let mut metrics_reporter = blockmatrix::network::MetricsReporter::new(metrics_node_id);
        let os_abs = create_os_abstraction().ok();
        let mut cycle_count: u64 = 0;
        loop {
            interval.tick().await;
            cycle_count += 1;
            refresh_routes(&self.network.connected_nodes(), &self.peer_coords).await;
            self.prune_reflectors().await;
            if self.network.is_anonymous().await {
                continue;
            }
            if self.is_reflector {
                send_reflector_heartbeat(&self.blockchain, &self.network, &self.network_id).await;
            }
            if cycle_count.is_multiple_of(6) {
                self.emit_metrics(&mut metrics_reporter, os_abs.as_deref())
                    .await;
            }
        }
    }

    async fn prune_reflectors(&self) {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let pruned = self.reflector_pool.lock().await.prune_stale(now_ms);
        if pruned > 0 {
            debug!("Pruned {} stale reflector(s)", pruned);
        }
    }

    async fn emit_metrics(
        &self,
        metrics_reporter: &mut blockmatrix::network::MetricsReporter,
        os_abs: Option<&dyn blockmatrix::os_integration::OsAbstraction>,
    ) {
        let connected_nodes = self.network.get_connected_nodes().await;
        let chain_h = self.blockchain.get_height().await;
        let peers = connected_nodes.len();
        let shards = self.shard_store.count().await;
        let (cpu, mem) = os_abs
            .and_then(|os| os.get_resource_usage().ok())
            .map(|u| (u.cpu_usage_percent, u.memory_usage_percent))
            .unwrap_or((0.0, 0.0));
        let frame_bytes = metrics_reporter.build_capacity_frame(chain_h, peers, shards, cpu, mem);
        metrics_reporter
            .push_to_peers(&frame_bytes, &connected_nodes)
            .await;
    }
}
