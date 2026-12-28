// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Blocks of which only the header is kept.

use super::NodeBlockchain;
use crate::blockchain::block::BlockHeader;

impl NodeBlockchain {
    /// Insert block headers for lightweight chain verification.
    /// Headers are stored separately from full blocks -- they prove chain
    /// integrity without requiring full block data.
    ///
    /// Returns the number of new headers inserted.
    pub async fn insert_received_headers(
        &self,
        headers: Vec<BlockHeader>,
    ) -> Result<usize, String> {
        let mut stored_headers = self.headers.write().await;
        let mut count = 0;
        for header in headers {
            if let std::collections::hash_map::Entry::Vacant(e) = stored_headers.entry(header.index)
            {
                e.insert(header);
                count += 1;
            }
        }
        Ok(count)
    }

    /// Get a block header by index. Returns from full blocks first, then stored headers.
    pub async fn get_header(&self, index: u64) -> Option<BlockHeader> {
        // Check full blocks first
        let blocks = self.blocks.read().await;
        if let Some(block) = blocks.get(&index) {
            return Some(block.header());
        }
        drop(blocks);
        // Then check stored headers
        let headers = self.headers.read().await;
        headers.get(&index).cloned()
    }

    /// Get the highest known height (full blocks or headers).
    pub async fn get_known_height(&self) -> u64 {
        let chain_height = self.get_height().await;
        let header_height = {
            let headers = self.headers.read().await;
            headers.keys().max().copied().unwrap_or(0)
        };
        chain_height.max(header_height)
    }

    /// Check if a full block (not just a header) exists at the given index.
    pub async fn has_full_block(&self, index: u64) -> bool {
        self.blocks.read().await.contains_key(&index)
    }

    /// Return the contiguous range of block indices for which full blocks exist.
    ///
    /// Returns `(start, end)` inclusive. If there are gaps, this returns the
    /// smallest and largest indices that have full blocks (the node's
    /// participation span). Returns `(0, 0)` if only the genesis block exists.
    pub async fn get_participation_range(&self) -> (u64, u64) {
        let blocks = self.blocks.read().await;
        if blocks.is_empty() {
            return (0, 0);
        }
        let min = blocks.keys().min().copied().unwrap_or(0);
        let max = blocks.keys().max().copied().unwrap_or(0);
        (min, max)
    }

    /// Convert full blocks within a range to headers-only.
    ///
    /// For each block in the range that exists as a full block, its header
    /// is extracted and stored in the `headers` map, then the full block is
    /// removed from `blocks`. This allows nodes to stop participating in a
    /// segment while retaining chain integrity verification capability.
    ///
    /// The genesis block (index 0) is never pruned.
    pub async fn prune_to_headers(&self, range: std::ops::Range<u64>) {
        let mut blocks = self.blocks.write().await;
        let mut headers = self.headers.write().await;
        let mut hash_index = self.hash_index.write().await;
        let mut stats = self.stats.write().await;
        // S3.1: acquired last, per the documented lock order.
        let mut asset_index = self.asset_index.write().await;

        for index in range {
            // Never prune genesis
            if index == 0 {
                continue;
            }
            if let Some(block) = blocks.remove(&index) {
                // Store header for integrity verification
                headers.insert(index, block.header());
                hash_index.remove(&block.hash);
                // S3.1: undo this block's contribution so the derived index
                // can never name a block the chain no longer holds in full.
                asset_index.remove_block(index);
                stats.total_blocks = stats.total_blocks.saturating_sub(1);
                stats.total_data_size = stats.total_data_size.saturating_sub(block.size());
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/headers.rs"]
mod tests;
