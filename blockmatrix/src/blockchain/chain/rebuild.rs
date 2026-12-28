// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! A chain from stored blocks, or on another genesis.

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::info;

use super::{ChainStats, NodeBlockchain};
use crate::blockchain::asset_index::AssetChainIndex;
use crate::blockchain::attestations::MirrorAttestationPool;
use crate::blockchain::block::Block;
use crate::blockchain::validation::ChainValidator;
use crate::matrix::coordinate::MatrixCoordinate;
use crate::proof_of_state::validation_service::ValidationService;

impl NodeBlockchain {
    /// Reconstruct a blockchain from persisted blocks.
    ///
    /// Used on restart to rebuild the in-memory chain from blocks loaded
    /// from disk via `BlockchainStorage`. Validates chain integrity
    /// (previous_hash linkage) and rebuilds all indices.
    pub fn from_blocks(
        node_coordinate: MatrixCoordinate,
        blocks: Vec<Block>,
    ) -> Result<Self, String> {
        Self::from_blocks_with_service(node_coordinate, blocks, ValidationService::new())
    }

    /// Shared body for [`from_blocks`](Self::from_blocks): rebuild the chain
    /// from persisted blocks with the supplied state-proof validator.
    pub(super) fn from_blocks_with_service(
        node_coordinate: MatrixCoordinate,
        mut blocks: Vec<Block>,
        state_proof_validator: ValidationService,
    ) -> Result<Self, String> {
        if blocks.is_empty() {
            return Err("Cannot create blockchain from empty block list".to_string());
        }

        blocks.sort_by_key(|b| b.index);

        if blocks[0].index != 0 {
            return Err(format!(
                "First block must be genesis (index 0), got index {}",
                blocks[0].index,
            ));
        }

        // Validate chain integrity: each block's previous_hash must match
        // the prior block's hash (skip genesis which has no predecessor)
        for i in 1..blocks.len() {
            if blocks[i].previous_hash != blocks[i - 1].hash {
                return Err(format!(
                    "Chain integrity violation at block {}: previous_hash {} != block {}'s hash {}",
                    blocks[i].index,
                    blocks[i].previous_hash,
                    blocks[i - 1].index,
                    blocks[i - 1].hash,
                ));
            }
        }

        // Rebuild indices
        let mut block_map = HashMap::with_capacity(blocks.len());
        let mut hash_index = HashMap::with_capacity(blocks.len());
        let mut total_data_size = 0usize;

        for block in &blocks {
            block_map.insert(block.index, block.clone());
            hash_index.insert(block.hash.clone(), block.index);
            total_data_size += block.size();
        }

        // S3.1: rebuild the derived per-asset index from the restored blocks.
        // This is the restart path — an index built here must equal one that
        // was maintained incrementally over the same blocks.
        let asset_index = AssetChainIndex::rebuild(blocks.iter());

        let head = blocks.last().cloned();
        let chain_height = head.as_ref().map(|b| b.index).unwrap_or(0);

        let stats = ChainStats {
            total_blocks: blocks.len() as u64,
            chain_height,
            total_data_size,
        };

        info!(
            "Restored blockchain for node ({},{},{}) -- {} blocks, height {}",
            node_coordinate.x,
            node_coordinate.y,
            node_coordinate.z,
            blocks.len(),
            chain_height,
        );

        Ok(NodeBlockchain {
            node_coordinate,
            blocks: Arc::new(RwLock::new(block_map)),
            hash_index: Arc::new(RwLock::new(hash_index)),
            head: Arc::new(RwLock::new(head)),
            validator: ChainValidator::new(),
            state_proof_validator: Arc::new(state_proof_validator),
            stats: Arc::new(RwLock::new(stats)),
            genesis_auth: Arc::new(RwLock::new(None)),
            headers: Arc::new(RwLock::new(HashMap::new())),
            orphans: Arc::new(RwLock::new(HashMap::new())),
            signer: None,
            block_sink: None,
            append_lock: Arc::new(tokio::sync::Mutex::new(())),
            asset_index: Arc::new(RwLock::new(asset_index)),
            mirror_attestations: Arc::new(RwLock::new(MirrorAttestationPool::new())),
            received_chains: Arc::new(RwLock::new(
                crate::blockchain::accept::ReceivedAssetStore::new(),
            )),
        })
    }

    /// Adopt a foreign network's genesis block, replacing the local chain.
    /// This is used when joining a network -- the node discards its independent
    /// chain and starts from the network's genesis.
    ///
    /// Returns error if the genesis block's index is not 0 or hash verification fails.
    ///
    /// # NOT WIRED — it would desynchronise memory from disk (S3.0 QA note)
    ///
    /// This clears `blocks`, `hash_index` and `head` and reseeds them WITHOUT
    /// notifying [`block_sink`](Self::block_sink). On a chain with a durable
    /// sink attached, the on-disk chain would keep the old genesis and every
    /// old block while memory holds the new root — the exact
    /// memory-ahead-of-disk divergence the S3.0 write-through exists to
    /// prevent, only inverted. Nothing in production calls this today
    /// (`SyncManager::record_network_genesis` deliberately records a network's
    /// root NON-destructively instead). Adopting a network chain for real needs
    /// a container that holds the device chain and adopted network chains side
    /// by side, with its own durable roots — that is S3.4's job. Do not wire
    /// this into a sink-bearing chain before then.
    pub async fn adopt_genesis(&self, genesis: Block) -> Result<(), String> {
        if genesis.index != 0 {
            return Err(format!(
                "Genesis block must have index 0, got {}",
                genesis.index,
            ));
        }
        if !genesis.verify_hash() {
            return Err("Genesis block hash verification failed".to_string());
        }

        let mut blocks = self.blocks.write().await;
        let mut hash_index = self.hash_index.write().await;
        let mut head = self.head.write().await;
        let mut stats = self.stats.write().await;
        // S3.1: acquired last, per the documented lock order.
        let mut asset_index = self.asset_index.write().await;

        blocks.clear();
        hash_index.clear();
        asset_index.clear();

        blocks.insert(genesis.index, genesis.clone());
        hash_index.insert(genesis.hash.clone(), genesis.index);
        asset_index.index_block(&genesis);
        *head = Some(genesis.clone());

        *stats = ChainStats {
            total_blocks: 1,
            chain_height: 0,
            total_data_size: genesis.size(),
        };

        info!(
            "Adopted foreign genesis block (hash: {}...)",
            hypermesh_lib::shorten(&genesis.hash, 8),
        );

        Ok(())
    }
}

#[cfg(test)]
#[path = "tests/rebuild.rs"]
mod tests;
