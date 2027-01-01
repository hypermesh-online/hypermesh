// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! How busy this node and its peers are.
//!
//! A node measures itself and tells its peers every half minute, blurred by NGauge's privacy filter;
//! an anonymous node tells nobody. What a peer says is used for the order in which peers are asked
//! to keep shards ([`super::placement`]) and is shown to the user. It is that peer's word and proves
//! nothing, so nobody is trusted or refused for it.

use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

use futures::future::join_all;
use hypermesh_lib::PrivacyMode;
use ngauge::streaming::{LoadSnapshot, MetricsFrame, MetricsPayload, MetricsPublisher};
use tracing::debug;

use super::connected_peer_routes::NetworkNodes;
use super::message_handlers::TAG_METRICS;
use super::shard_store::ShardStore;
use super::shard_transport::peer_shard_id;
use super::{NetworkManager, NetworkNode};
use crate::os_integration::{create_os_abstraction, OsAbstraction};

/// How often a [`LoadReporter`] wants its [`round`](LoadReporter::round).
pub const ROUND: Duration = Duration::from_secs(5);
/// Peers are told every so many rounds, a new one in the next.
const ROUNDS_PER_REPORT: u32 = 6;
/// What a peer said longer ago is not used any more.
const OUTDATED: Duration = Duration::from_secs(120);
/// Time for a peer to take a report.
const PATIENCE: Duration = Duration::from_secs(3);
/// No report is longer.
const LARGEST_REPORT: usize = 4096;

/// What a peer said of itself, and when this node heard it.
#[derive(Debug, Clone)]
pub struct HeardLoad {
    pub load: LoadSnapshot,
    pub at: Instant,
}

impl NetworkNode {
    /// What this peer said of itself lately.
    pub fn current_load(&self) -> Option<&HeardLoad> {
        self.load
            .as_ref()
            .filter(|heard| heard.at.elapsed() < OUTDATED)
    }

    /// Whether this peer said that it would not keep `bytes` more.
    pub fn says_it_is_full(&self, bytes: usize) -> bool {
        self.current_load()
            .is_some_and(|heard| heard.load.lendable_bytes < bytes as u64)
    }
}

/// What this node measured of itself last.
#[derive(Debug, Clone)]
pub struct Measured {
    pub load: LoadSnapshot,
    /// Bytes per second through the machine's network interfaces.
    pub received_per_sec: Option<u64>,
    pub sent_per_sec: Option<u64>,
    /// What the peers were told last. The same is told to everyone who may ask: a new answer to
    /// every question would let the blur be averaged out.
    told: Option<MetricsFrame>,
}

impl NetworkManager {
    pub fn measured(&self) -> Option<Measured> {
        let measured = self.measured.lock();
        measured.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// What anybody may know of this node's load: nothing, unless it is a public one.
    pub async fn public_load(&self) -> Option<MetricsFrame> {
        let is_public = *self.privacy_mode.read().await == PrivacyMode::PUBLIC;
        self.measured()?.told.filter(|_| is_public)
    }
}

/// Measures this node and tells its peers.
pub struct LoadReporter {
    network: Arc<NetworkManager>,
    shards: Arc<ShardStore>,
    os: Option<Box<dyn OsAbstraction>>,
    publisher: MetricsPublisher,
    started: Instant,
    rounds: u32,
    report: Option<MetricsFrame>,
    /// The connections over which the current report has gone.
    told: Vec<Arc<stoq::Connection>>,
}

impl LoadReporter {
    /// The first round is due one [`ROUND`] from now: shares and rates are measured in between.
    pub async fn new(network: Arc<NetworkManager>, shards: Arc<ShardStore>) -> Self {
        let os = create_os_abstraction().ok();
        if let Some(os) = &os {
            let _ = os.get_resource_usage();
        }
        let publisher = MetricsPublisher::new(
            peer_shard_id(network.signer.node_id()),
            *network.privacy_mode.read().await,
            1.0,
            ROUND.as_secs() * u64::from(ROUNDS_PER_REPORT),
        );
        Self {
            network,
            shards,
            os,
            publisher,
            started: Instant::now(),
            rounds: 0,
            report: None,
            told: Vec::new(),
        }
    }

    pub async fn round(&mut self) {
        let mut measured = self.measure();
        if !self.network.is_anonymous().await {
            self.tell_peers(&measured.load).await;
            measured.told = self.report.clone();
        }
        let shown = self.network.measured.lock();
        *shown.unwrap_or_else(PoisonError::into_inner) = Some(measured);
    }

    fn measure(&self) -> Measured {
        let usage = self.os.as_ref().and_then(|os| os.get_resource_usage().ok());
        let usage = usage.as_ref();
        let (kept_bytes, _) = self.shards.lent();
        Measured {
            load: LoadSnapshot {
                cpu: usage.and_then(|now| Some(now.cpu_usage_percent? / 100.0)),
                memory: usage.map(|now| now.memory_usage_percent / 100.0),
                kept_bytes,
                lendable_bytes: self.shards.lendable(),
                uptime_secs: self.started.elapsed().as_secs(),
            },
            received_per_sec: usage.and_then(|now| now.network_rx_bytes_per_sec),
            sent_per_sec: usage.and_then(|now| now.network_tx_bytes_per_sec),
            told: None,
        }
    }

    /// Send the current report, or a new one if it is time, to every peer that does not have it.
    async fn tell_peers(&mut self, load: &LoadSnapshot) {
        if self.rounds.is_multiple_of(ROUNDS_PER_REPORT) {
            self.report = self.publisher.publish_load(load.clone());
            self.told.clear();
        }
        self.rounds = self.rounds.wrapping_add(1);
        let report = self.report.as_ref().and_then(|frame| frame.encode().ok());
        let Some(report) = report else { return };

        let linked = self.network.linked_peers().await;
        self.told
            .retain(|told| linked.iter().any(|(_, link)| Arc::ptr_eq(link, told)));
        let told = &self.told;
        let sending = linked
            .into_iter()
            .filter(|(_, link)| !told.iter().any(|told| Arc::ptr_eq(link, told)))
            .map(|(peer, link)| tell(peer, link, &report));
        let taken = join_all(sending).await;
        self.told.extend(taken.into_iter().flatten());
    }
}

/// The connection, if the report has gone over it.
async fn tell(
    peer: NetworkNode,
    link: Arc<stoq::Connection>,
    report: &[u8],
) -> Option<Arc<stoq::Connection>> {
    let sending = peer.send_tagged(TAG_METRICS, report);
    match tokio::time::timeout(PATIENCE, sending).await {
        Ok(Ok(())) => Some(link),
        failed => {
            debug!(
                "Peer {} was not told this node's load: {failed:?}",
                peer.node_id
            );
            None
        }
    }
}

/// Note what `peer` says of its own load.
pub(super) async fn hear(report: &[u8], peer: &str, nodes: &NetworkNodes) {
    match read_report(report, peer) {
        Ok(load) => {
            let at = Instant::now();
            if let Some(node) = nodes.write().await.get_mut(peer) {
                node.load = Some(HeardLoad { load, at });
            }
        }
        Err(why) => debug!("What peer {peer} says of its load is not used: {why}"),
    }
}

fn read_report(report: &[u8], peer: &str) -> Result<LoadSnapshot, String> {
    if report.len() > LARGEST_REPORT {
        return Err(format!("{} bytes are no report", report.len()));
    }
    let frame = MetricsFrame::decode(report).map_err(|e| e.to_string())?;
    if frame.source_node != peer_shard_id(peer) {
        return Err(format!("it speaks for {}", frame.source_node));
    }
    match frame.payload {
        MetricsPayload::Load(load) => Ok(load.within_bounds()),
        _ => Err("it is about something else".into()),
    }
}

#[cfg(test)]
#[path = "tests/load.rs"]
mod tests;
