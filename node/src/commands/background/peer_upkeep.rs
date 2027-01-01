//! Peer upkeep: routes, stale reflectors, heartbeats and this node's load.
//!
//! Assets are synced by `network::asset_presenter`; no blocks change hands.
use super::*;
use blockmatrix::blockchain::node_chain::NodeBlockchain;
use blockmatrix::network::connected_peer_routes::{refresh_routes, ConnectedPeerRoutes};
use blockmatrix::network::load::{self, LoadReporter};
use std::sync::Arc;
use tokio::sync::Mutex;

pub(crate) struct PeerUpkeep {
    pub(crate) reflector_pool: Arc<Mutex<ReflectorPool>>,
    pub(crate) blockchain: Arc<NodeBlockchain>,
    pub(crate) network: Arc<NetworkManager>,
    pub(crate) peer_coords: ConnectedPeerRoutes,
    pub(crate) network_id: String,
    pub(crate) is_reflector: bool,
    pub(crate) load: LoadReporter,
}

impl PeerUpkeep {
    pub(super) async fn run(mut self) {
        let first = tokio::time::Instant::now() + load::ROUND;
        let mut interval = tokio::time::interval_at(first, load::ROUND);
        loop {
            interval.tick().await;
            refresh_routes(&self.network.connected_nodes(), &self.peer_coords).await;
            self.prune_reflectors().await;
            self.load.round().await;
            if self.is_reflector && !self.network.is_anonymous().await {
                send_reflector_heartbeat(&self.blockchain, &self.network, &self.network_id).await;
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
}
