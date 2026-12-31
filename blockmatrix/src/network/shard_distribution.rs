// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Sends an asset's shards to the peers they were placed on.
//!
//! The placement authority ([`place_shards`]) names a peer for every shard. What that peer does
//! not take, because it lends no more space or is gone, is placed again on the others. A shard
//! that nobody takes stays here only.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use futures::{FutureExt, StreamExt};
use hypermesh_lib::{ContentHash, PrivacyMode};

use crate::assets::pipeline::sharding::Shard;
use crate::distribution::ShardPlacement;
use crate::network::placement::{place_shards, Held};
use crate::network::shard_transport::{peer_shard_id, ShardTransport};
use crate::network::NetworkNode;

/// Shards on their way at once.
const AT_ONCE: usize = 8;
/// After this long no further peers are tried. What is left goes to peers later (`keeping`).
const TIME_FOR_OTHERS: Duration = Duration::from_secs(12);

/// What became of an asset's shards.
#[derive(Debug, Default)]
pub struct NetworkDistributionResult {
    /// Where each shard was placed last, by its index, and whether that peer keeps it.
    pub placed: BTreeMap<usize, (ShardPlacement, bool)>,
    /// What the peers said that did not take a shard, by node id.
    pub reasons: BTreeMap<String, String>,
}

impl NetworkDistributionResult {
    fn is_kept(&self, shard: &Shard) -> bool {
        let placed = self.placed.get(&shard.metadata.index);
        placed.is_some_and(|(_, kept)| *kept)
    }
}

/// Send every shard to the peer in `placements`, which was computed over `peers`, or else to
/// another of them. `held` is what they keep of the asset already.
pub async fn distribute_to_peers(
    shards: &[Shard],
    asset_id: &str,
    privacy: PrivacyMode,
    mut placements: Vec<ShardPlacement>,
    mut peers: Vec<NetworkNode>,
    held: &Held,
    transport: &dyn ShardTransport,
) -> NetworkDistributionResult {
    let began = Instant::now();
    let mut result = NetworkDistributionResult::default();
    while !placements.is_empty() {
        offer(shards, placements, transport, &mut result).await;
        let left: Vec<Shard> = shards
            .iter()
            .filter(|shard| !result.is_kept(shard))
            .cloned()
            .collect();
        if left.is_empty() || began.elapsed() > TIME_FOR_OTHERS {
            break;
        }
        peers.retain(|peer| !result.reasons.contains_key(&peer.node_id));
        let mut held = held.clone();
        for (placement, _) in result.placed.values().filter(|(_, kept)| *kept) {
            *held.entry(placement.node_id.clone()).or_default() += 1;
        }
        placements = place_shards(&peers, &left, &held, asset_id, privacy).await;
    }
    let kept = result.placed.values().filter(|(_, kept)| *kept).count();
    tracing::info!(
        "Shard distribution: peers keep {kept} of {} shards {:?}",
        shards.len(),
        result.reasons
    );
    result
}

/// Offer each shard to its peer once. A peer that does not take one is not asked again.
async fn offer(
    shards: &[Shard],
    placements: Vec<ShardPlacement>,
    transport: &dyn ShardTransport,
    result: &mut NetworkDistributionResult,
) {
    let mut waiting = placements.into_iter();
    let mut under_way = futures::stream::FuturesUnordered::new();
    loop {
        while under_way.len() < AT_ONCE {
            let Some(placement) = waiting.next() else {
                break;
            };
            let index = placement.shard_index;
            let shard = shards.iter().find(|s| s.metadata.index == index);
            match shard.filter(|_| !result.reasons.contains_key(&placement.node_id)) {
                Some(shard) => under_way.push(send(transport, shard, placement).boxed()),
                None => drop(result.placed.insert(index, (placement, false))),
            }
        }
        let Some((placement, answer)) = under_way.next().await else {
            return;
        };
        if let Err(reason) = &answer {
            let peer = placement.node_id.clone();
            result.reasons.insert(peer, reason.clone());
        }
        let index = placement.shard_index;
        result.placed.insert(index, (placement, answer.is_ok()));
    }
}

async fn send(
    transport: &dyn ShardTransport,
    shard: &Shard,
    placement: ShardPlacement,
) -> (ShardPlacement, Result<(), String>) {
    let node_id = peer_shard_id(&placement.node_id);
    let hash = ContentHash(*blake3::hash(&shard.data).as_bytes());
    let answer = transport.send_shard(&node_id, &hash, &shard.data).await;
    (placement, answer.map_err(|e| e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::pipeline::sharding::ShardMetadata;
    use crate::matrix::coordinate::MatrixCoordinate;
    use crate::network::shard_transport::MockShardTransport;

    fn shard(index: usize) -> Shard {
        Shard {
            data: vec![index as u8; 100],
            metadata: ShardMetadata {
                index,
                is_parity: false,
                size: 100,
                original_size: 100,
                hash: String::new(),
            },
        }
    }

    fn peer(id: &str, x: i64) -> NetworkNode {
        NetworkNode {
            coordinate: MatrixCoordinate::new(x, 0, 0).expect("test: cell"),
            address: "[::1]:9292".parse().expect("test: address"),
            node_id: id.into(),
            privacy_mode: PrivacyMode::PUBLIC,
            connection: None,
            load: None,
        }
    }

    /// Six shards over the peers `ids`, of which `away` cannot be reached.
    async fn distributed(ids: &[&str], away: &[&str]) -> NetworkDistributionResult {
        let shards: Vec<Shard> = (0..6).map(shard).collect();
        let peers: Vec<_> = ids
            .iter()
            .zip(1..)
            .map(|(id, x)| peer(id, x * 10))
            .collect();
        let transport = MockShardTransport::new();
        for id in away {
            transport.set_unreachable(&peer_shard_id(id)).await;
        }
        let placements =
            place_shards(&peers, &shards, &Held::new(), "asset", PrivacyMode::PUBLIC).await;
        assert_eq!(placements.len(), if ids.is_empty() { 0 } else { 6 });
        let nothing_yet = Held::new();
        let result = distribute_to_peers(
            &shards,
            "asset",
            PrivacyMode::PUBLIC,
            placements,
            peers,
            &nothing_yet,
            &transport,
        );
        let result = result.await;
        let kept = result.placed.values().filter(|(_, kept)| *kept).count();
        assert_eq!(kept, transport.shard_count().await);
        result
    }

    #[tokio::test]
    async fn what_one_peer_does_not_take_goes_to_the_others() {
        for away in [&["a"][..], &["b"], &["c"], &["a", "b"], &["b", "c"]] {
            let result = distributed(&["a", "b", "c"], away).await;
            let holders = result.placed.values();
            let holders: Vec<_> = holders
                .map(|(p, kept)| (p.node_id.as_str(), *kept))
                .collect();
            assert_eq!(holders.len(), 6);
            for (holder, kept) in holders {
                assert!(kept && !away.contains(&holder), "{away:?}: {holder}");
            }
            assert!(result.reasons.keys().all(|id| away.contains(&id.as_str())));
        }
    }

    #[tokio::test]
    async fn a_shard_nobody_takes_is_not_said_to_be_kept() {
        let result = distributed(&["a", "b"], &["a", "b"]).await;
        assert_eq!(result.placed.len(), 6);
        assert!(result.placed.values().all(|(_, kept)| !kept));
        assert_eq!(result.reasons.len(), 2);
        assert!(distributed(&[], &[]).await.placed.is_empty());
    }
}
