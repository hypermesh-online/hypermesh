// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! A transport in memory, for tests of what is built on it.

use async_trait::async_trait;
use hypermesh_lib::{ContentHash, NodeId};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::ShardTransport;
use crate::transport::error::TransportError;

/// In-memory mock shard transport for testing.
///
/// Stores shards in a `HashMap` keyed by `(node_id_hex, shard_id_hex)`.
/// All operations succeed unless a node is in the `unreachable` set.
pub struct MockShardTransport {
    /// Stored shards: (node_hex, shard_hex) -> data
    shards: Arc<RwLock<HashMap<(String, String), Vec<u8>>>>,
    /// Set of unreachable node IDs (hex)
    unreachable: Arc<RwLock<Vec<String>>>,
}

impl MockShardTransport {
    /// Create a new empty mock transport.
    pub fn new() -> Self {
        Self {
            shards: Arc::new(RwLock::new(HashMap::new())),
            unreachable: Arc::new(RwLock::new(Vec::new())),
        }
    }

    /// Mark a node as unreachable.
    pub async fn set_unreachable(&self, node_id: &NodeId) {
        self.unreachable.write().await.push(node_id.to_hex());
    }

    /// Pre-populate a shard (simulating a remote node having data).
    pub async fn insert_shard(&self, node_id: &NodeId, shard_id: &ContentHash, data: Vec<u8>) {
        let key = (node_id.to_hex(), hex::encode(shard_id.0));
        self.shards.write().await.insert(key, data);
    }

    /// Get the number of stored shards.
    pub async fn shard_count(&self) -> usize {
        self.shards.read().await.len()
    }
}

impl Default for MockShardTransport {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ShardTransport for MockShardTransport {
    async fn send_shard(
        &self,
        target: &NodeId,
        shard_id: &ContentHash,
        data: &[u8],
    ) -> Result<(), TransportError> {
        let unreachable = self.unreachable.read().await;
        if unreachable.contains(&target.to_hex()) {
            return Err(TransportError::NoConnection(format!(
                "node {} is unreachable",
                target.to_hex()
            )));
        }

        let key = (target.to_hex(), hex::encode(shard_id.0));
        self.shards.write().await.insert(key, data.to_vec());
        Ok(())
    }

    async fn fetch_shard(
        &self,
        source: &NodeId,
        shard_id: &ContentHash,
    ) -> Result<Vec<u8>, TransportError> {
        let unreachable = self.unreachable.read().await;
        if unreachable.contains(&source.to_hex()) {
            return Err(TransportError::NoConnection(format!(
                "node {} is unreachable",
                source.to_hex()
            )));
        }

        let key = (source.to_hex(), hex::encode(shard_id.0));
        let shards = self.shards.read().await;
        shards.get(&key).cloned().ok_or_else(|| {
            TransportError::Network(format!(
                "shard {} not found on node {}",
                hex::encode(shard_id.0),
                source.to_hex()
            ))
        })
    }

    async fn is_reachable(&self, node: &NodeId) -> bool {
        let unreachable = self.unreachable.read().await;
        !unreachable.contains(&node.to_hex())
    }
}
