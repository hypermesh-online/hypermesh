// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Sends an asset's shards to the peers they were placed on.
//!
//! The placement authority ([`crate::network::placement::place_shards`] →
//! [`crate::distribution::distribute_shards_pos_aware`]) names a peer for every
//! shard. A shard without one, or whose peer cannot be reached, stays here only.

use crate::distribution::ShardPlacement;
use crate::network::shard_transport::{peer_shard_id, ShardTransport};
use crate::network::NetworkNode;
use hypermesh_lib::ContentHash;

/// Result of distributing shards to network peers.
#[derive(Debug, Default)]
pub struct NetworkDistributionResult {
    /// The shards that reached their peer, by index.
    pub delivered: Vec<usize>,
    /// Number of send attempts that failed.
    pub failed: usize,
}

/// Send every placed shard to its peer.
///
/// `shards` are all shards of the asset in order, `peers` the connected peers
/// that `placements` was computed over.
pub async fn distribute_to_peers(
    shards: &[(ContentHash, Vec<u8>)],
    placements: &[ShardPlacement],
    peers: &[NetworkNode],
    transport: &dyn ShardTransport,
) -> NetworkDistributionResult {
    let mut result = NetworkDistributionResult::default();
    for placement in placements {
        let connected =
            |peer: &&NetworkNode| peer.node_id == placement.node_id && peer.connection.is_some();
        let index = placement.shard_index;
        let (Some((hash, data)), Some(peer)) = (shards.get(index), peers.iter().find(connected))
        else {
            continue;
        };
        if send_shard_to_peer(transport, peer, index, hash, data).await {
            result.delivered.push(index);
        } else {
            result.failed += 1;
        }
    }
    tracing::info!(
        "Shard distribution: {} of {} sent, {} failed",
        result.delivered.len(),
        shards.len(),
        result.failed
    );
    result
}

/// Send a single shard to a peer. Returns true on success.
async fn send_shard_to_peer(
    transport: &dyn ShardTransport,
    peer: &NetworkNode,
    shard_index: usize,
    shard_hash: &ContentHash,
    shard_data: &[u8],
) -> bool {
    let node_id = peer_shard_id(&peer.node_id);
    match transport.send_shard(&node_id, shard_hash, shard_data).await {
        Ok(()) => {
            tracing::debug!(
                "Shard {} sent to peer {}",
                shard_index,
                &peer.node_id[..8.min(peer.node_id.len())],
            );
            true
        }
        Err(e) => {
            tracing::warn!(
                "Shard {} send to {} failed: {e}",
                shard_index,
                &peer.node_id[..8.min(peer.node_id.len())],
            );
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::shard_transport::MockShardTransport;

    #[tokio::test]
    async fn a_shard_whose_peer_has_no_connection_is_not_sent() {
        let position = crate::matrix::coordinate::MatrixCoordinate::origin();
        let placement = ShardPlacement {
            shard_index: 0,
            position,
            node_id: "away".into(),
            octant: 0,
            distance_from_origin: 0.0,
        };
        let peer = NetworkNode {
            coordinate: position,
            address: "[::1]:9292".parse().expect("test: valid addr"),
            node_id: "away".into(),
            privacy_mode: crate::bootstrap::PrivacyMode::PUBLIC,
            connection: None,
        };
        let shards = [(ContentHash([0xAA; 32]), vec![1, 2, 3])];
        let transport = MockShardTransport::new();
        let result = distribute_to_peers(&shards, &[placement], &[peer], &transport).await;
        assert!(result.delivered.is_empty() && result.failed == 0);
        assert_eq!(transport.shard_count().await, 0);
    }
}
