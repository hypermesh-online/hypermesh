// Written by Richard Christopher, Copyright 2026 HyperMesh Foundation
// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Store-path placement glue (P4) — the single live caller of the placement
//! authority.
//!
//! ## What this replaces
//!
//! The live store path used to place shards through the pipeline's
//! `MatrixDistributor`, which (because `register_node` was never called in
//! production) always fell through to a synthetic golden-ratio sphere geometry
//! unrelated to any real node. That engine is deleted. This module is the seam
//! that puts the *real* placement path on the live store flow:
//!
//! - **WHO** — [`crate::distribution::distribute_shards_pos_aware`] →
//!   [`crate::distribution::get_eligible_nodes`] decides which connected peers
//!   are PoS-eligible to hold this asset's shards. PoS is authorization, never a
//!   magnitude.
//! - **WHERE** — each eligible peer's coordinate comes from the measured-RTT
//!   proximity provider (P3, [`crate::network::locality`]). Peers we have not
//!   measured fall back to their announced matrix coordinate — deterministic,
//!   never fabricated.
//! - **ORDER** — a peer that left something unanswered in the last minute, or said it keeps nothing
//!   more ([`crate::network::load`]), is chosen only when there is no other. It is asked all the
//!   same then: that may be out of date.
//! - **execute** — the octant optimizer places shards within the eligible pool.
//!
//! ## Cold start (documented deterministic fallback)
//!
//! With no connected peers — or none eligible — there is nowhere remote to
//! place, so this returns an empty placement set and the store path keeps every
//! shard local (exactly what `distribute_to_peers` already does for an empty
//! peer set). No synthetic geometry is ever produced.

use std::collections::BTreeMap;

use hypermesh_lib::protocol::ErasureCodingParams;
use hypermesh_lib::{AccessScope, PrivacyMode};

use crate::assets::pipeline::sharding::Shard;
use crate::distribution::{distribute_shards_pos_aware, NodeInfo, ShardPlacement};
use crate::matrix::coordinate::MatrixCoordinate;
use crate::network::locality::provider_from_nodes;
use crate::network::NetworkNode;
use crate::proof_of_state::validation::DefaultStateAuthenticator;

/// Map a node's `PrivacyMode` to the eligibility tier string understood by
/// `get_eligible_nodes`. Bounded (Private) assets place on `PrivateNetwork`
/// peers; Unbounded (Public/Anonymous) assets place on `FullPublic` peers.
///
/// The asset tier and each peer's tier are set from the SAME store-time
/// privacy mode, so peers operating in the asset's tier pass the eligibility
/// pre-filter and peers in a different tier are correctly excluded.
fn privacy_tier(mode: PrivacyMode) -> &'static str {
    if mode.scope == AccessScope::Bounded {
        "PrivateNetwork"
    } else {
        "FullPublic"
    }
}

/// The proximity-derived placement coordinate for a peer.
///
/// Measured peers use their RTT-embedded coordinate (P3); unmeasured peers
/// (cold start) fall back to the peer's announced matrix coordinate. Rounding
/// the continuous proximity position to an integer cell cannot fail for these
/// magnitudes, so the announced-coordinate path is the only real fallback.
fn peer_coordinate(locality: &ngauge::LocalityProvider, peer: &NetworkNode) -> MatrixCoordinate {
    match locality.coordinate_for(&peer.node_id) {
        Some(pos) => MatrixCoordinate::new(
            pos.x.round() as i64,
            pos.y.round() as i64,
            pos.z.round() as i64,
        )
        .unwrap_or(peer.coordinate),
        None => peer.coordinate,
    }
}

/// The peers that answer and did not say they are too full for these shards. If there are none,
/// those that answer, and if nobody does, all.
fn those_with_room(peers: &[NetworkNode], shards: &[Shard]) -> Vec<NetworkNode> {
    let largest = shards.iter().map(|shard| shard.data.len()).max();
    let answers = |peer: &NetworkNode| {
        let connection = peer.connection.as_ref();
        connection.is_none_or(|connection| !connection.leaves_unanswered())
    };
    let answering = those(peers, answers);
    those(&answering, |peer| {
        !peer.says_it_is_full(largest.unwrap_or(0))
    })
}

/// The peers that are `good`, or all if none is.
fn those(peers: &[NetworkNode], good: impl Fn(&NetworkNode) -> bool) -> Vec<NetworkNode> {
    let those: Vec<_> = peers.iter().filter(|peer| good(peer)).cloned().collect();
    if those.is_empty() {
        return peers.to_vec();
    }
    those
}

/// How many of an asset's shards a peer keeps already, by its node id.
pub type Held = BTreeMap<String, usize>;

/// Choose a peer for each of an asset's `shards`, in such a way that the asset outlives any one of
/// them: none is to keep more shards than the asset can lose, counting what it has `held` already.
/// Where there are too few peers for that, proximity alone decides.
pub async fn place_shards(
    peers: &[NetworkNode],
    shards: &[Shard],
    held: &Held,
    asset_id: &str,
    privacy_mode: PrivacyMode,
) -> Vec<ShardPlacement> {
    let mut peers = those_with_room(peers, shards);
    let mut chosen = choose_peers(&peers, shards, asset_id, privacy_mode).await;
    let Some(most) = most_per_peer(&peers, shards.len(), held) else {
        return chosen;
    };
    let mut held = held.clone();
    let mut placements = Vec::with_capacity(chosen.len());
    loop {
        let mut too_many = Vec::new();
        for placement in chosen {
            let count = held.entry(placement.node_id.clone()).or_default();
            if *count < most {
                *count += 1;
                placements.push(placement);
            } else {
                too_many.push(placement.shard_index);
            }
        }
        if too_many.is_empty() {
            return placements;
        }
        peers.retain(|peer| held.get(&peer.node_id).is_none_or(|count| *count < most));
        let left = shards.iter();
        let left = left.filter(|shard| too_many.contains(&shard.metadata.index));
        let left: Vec<Shard> = left.cloned().collect();
        chosen = choose_peers(&peers, &left, asset_id, privacy_mode).await;
    }
}

/// How many shards of an asset one peer may keep, so that the asset can do without that peer.
/// `None` if `peers` are too few to hold all `shards` that way.
fn most_per_peer(peers: &[NetworkNode], shards: usize, held: &Held) -> Option<usize> {
    let total = shards + held.values().sum::<usize>();
    let most = usize::from(ErasureCodingParams::for_total_shards(total)?.parity_shards);
    let has = |peer: &NetworkNode| held.get(&peer.node_id).copied().unwrap_or(0);
    let room: usize = peers
        .iter()
        .map(|peer| most.saturating_sub(has(peer)))
        .sum();
    (room >= shards).then_some(most)
}

/// Choose a live, PoS-eligible peer for each of an asset's shards, by proximity.
///
/// Returns one [`ShardPlacement`] per shard, at the matrix cell of the chosen
/// peer. How near the peer is decides who is chosen, but means nothing to
/// another node, so it is not what the placement says. On cold start (no peers) or when no peer is eligible,
/// returns an empty vector — the store path keeps every shard local. Never
/// fabricates positions.
async fn choose_peers(
    peers: &[NetworkNode],
    shards: &[Shard],
    asset_id: &str,
    privacy_mode: PrivacyMode,
) -> Vec<ShardPlacement> {
    if peers.is_empty() || shards.is_empty() {
        return Vec::new();
    }

    let tier = privacy_tier(privacy_mode);

    // WHERE: proximity coordinates for each live peer (P3).
    let locality = provider_from_nodes(peers);
    let nodes: Vec<NodeInfo> = peers
        .iter()
        .map(|p| {
            NodeInfo::new(
                p.node_id.clone(),
                peer_coordinate(&locality, p),
                tier.to_string(),
                // available_storage is DESCRIPTIVE only — capacity never gates
                // placement (PoSpace answers WHERE, not how-much).
                0,
                String::new(),
            )
        })
        .collect();

    // WHO + execute: PoS eligibility, then octant placement within the pool.
    let authenticator = DefaultStateAuthenticator::new();
    match distribute_shards_pos_aware(shards, asset_id, tier, &nodes, &authenticator).await {
        Ok(result) => {
            let cell = |placement: ShardPlacement| {
                let holder = peers.iter().find(|p| p.node_id == placement.node_id)?;
                Some(ShardPlacement {
                    position: holder.coordinate,
                    ..placement
                })
            };
            result.placements.into_iter().filter_map(cell).collect()
        }
        Err(e) => {
            tracing::debug!(
                "placement: no eligible peers for asset {asset_id}: {e}; keeping shards local"
            );
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::pipeline::sharding::{Shard, ShardMetadata};
    use std::net::SocketAddr;

    fn shard(index: usize) -> Shard {
        Shard {
            data: vec![0u8; 256],
            metadata: ShardMetadata {
                index,
                is_parity: false,
                size: 256,
                original_size: 256,
                hash: format!("hash-{index}"),
            },
        }
    }

    fn peer(node_id: &str, x: i64, y: i64, z: i64) -> NetworkNode {
        NetworkNode {
            coordinate: MatrixCoordinate::new(x, y, z).expect("test: valid coord"),
            address: "[::1]:9292"
                .parse::<SocketAddr>()
                .expect("test: valid addr"),
            node_id: node_id.to_string(),
            privacy_mode: PrivacyMode::PUBLIC,
            // No live connection → proximity is unmeasured → announced
            // coordinate is used (cold-start-per-peer fallback).
            connection: None,
            load: None,
        }
    }

    #[tokio::test]
    async fn cold_start_no_peers_keeps_local() {
        let placements =
            place_shards(&[], &[shard(0)], &Held::new(), "asset", PrivacyMode::PUBLIC).await;
        assert!(placements.is_empty(), "no peers → no remote placement");
    }

    #[tokio::test]
    async fn places_on_real_peer_coordinates_not_synthetic() {
        // Two real peers at KNOWN announced coordinates. Placement must land on
        // exactly those coordinates — never on a golden-ratio synthetic point.
        let peers = vec![peer("peer-a", 10, 0, 0), peer("peer-b", -10, 0, 0)];
        let shards = vec![shard(0), shard(1)];

        let placements = place_shards(
            &peers,
            &shards,
            &Held::new(),
            "round-trip-asset",
            PrivacyMode::PUBLIC,
        )
        .await;

        assert_eq!(placements.len(), 2, "one placement per shard");

        let real: std::collections::HashSet<(i64, i64, i64)> = peers
            .iter()
            .map(|p| (p.coordinate.x, p.coordinate.y, p.coordinate.z))
            .collect();
        for pl in &placements {
            let pos = (pl.position.x, pl.position.y, pl.position.z);
            assert!(
                real.contains(&pos),
                "placement {pos:?} must be a real peer coordinate, not synthetic geometry",
            );
            // The known peer node_id must be attached — proof this came from the
            // eligible-node path, not a fabricated position.
            assert!(
                pl.node_id == "peer-a" || pl.node_id == "peer-b",
                "placement must name a real eligible peer, got {}",
                pl.node_id,
            );
        }
    }

    /// Six shards, of which four are enough, over peers that are all in the same octant.
    async fn counts(ids: &[&str], held: &Held) -> Held {
        let peers: Vec<_> = ids
            .iter()
            .zip(1..)
            .map(|(id, x)| peer(id, x * 7, 1, 1))
            .collect();
        let given = 6 - held.values().sum::<usize>();
        let shards: Vec<_> = (0..given).map(shard).collect();
        let placed = place_shards(&peers, &shards, held, "asset", PrivacyMode::PUBLIC).await;
        let indices: std::collections::BTreeSet<_> = placed.iter().map(|p| p.shard_index).collect();
        assert_eq!(
            (placed.len(), indices.len()),
            (given, given),
            "each shard once"
        );
        let mut counts = held.clone();
        for placement in placed {
            *counts.entry(placement.node_id).or_default() += 1;
        }
        counts
    }

    #[tokio::test]
    async fn an_asset_outlives_any_one_of_its_keepers() {
        for ids in [&["a", "b", "c"][..], &["a", "b", "c", "d", "e", "f", "g"]] {
            let counts = counts(ids, &Held::new()).await;
            assert!(counts.values().all(|count| *count <= 2), "{counts:?}");
        }
        let held = Held::from([("a".to_string(), 2), ("b".to_string(), 1)]);
        let counts = counts(&["a", "b", "c", "d"], &held).await;
        assert!(counts.values().all(|count| *count <= 2), "{counts:?}");
    }

    #[tokio::test]
    async fn too_few_peers_keep_all_the_same() {
        let held = Held::from([("a".to_string(), 2), ("b".to_string(), 2)]);
        for (ids, held) in [
            (&["a"][..], &Held::new()),
            (&["a", "b"], &Held::new()),
            (&["a", "b"], &held),
        ] {
            assert_eq!(counts(ids, held).await.values().sum::<usize>(), 6);
        }
    }
}
