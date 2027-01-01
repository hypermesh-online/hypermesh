// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What the chain knows about an asset or a shard.

use super::NodeBlockchain;
use crate::blockchain::asset_index::{AssetChainIndex, AssetEntryLocator};
use crate::blockchain::present::is_public;

impl NodeBlockchain {
    /// Per-asset shard authorization anchor (F6).
    ///
    /// Returns `true` if the given `shard_id` is a shard of an asset
    /// registered on THIS chain — i.e., some block entry's
    /// `StoragePointer::Sharded` lists `shard_id` among its
    /// `shard_hashes`. Because every entry carries a validated, content-
    /// bound `StateProof`, a positive answer means the shard belongs to an
    /// asset whose registration this node has verified. Serving a shard is
    /// then bound to the asset's on-chain proof, not merely to coarse
    /// network membership.
    ///
    /// This is the authorization anchor; the requester's PoS authentication
    /// is enforced separately (see `peer_auth::verify_shard_access`).
    ///
    /// S3.1: answered from the [`AssetChainIndex`] in O(1). Semantically
    /// identical to the full-chain scan it replaces — the index records
    /// exactly the `StoragePointer::Sharded` shard hashes of exactly the
    /// blocks the chain holds.
    ///
    /// A public asset received from a peer counts too: its lineage and every
    /// signer were verified on arrival. That is what keeps an asset available
    /// from the nodes holding its shards while its owner is away. Of a private
    /// one those nodes know nothing but the shards they keep.
    pub async fn authorizes_shard(&self, shard_id: &[u8; 32]) -> bool {
        self.asset_index.read().await.authorizes_shard(shard_id)
            || self.received_entry_for_shard(shard_id).await.is_some()
    }

    /// Return the content-bound registration entry that authorizes `shard_id`,
    /// unless it is that of a private asset, which no peer may see.
    ///
    /// A6.6: when this node SERVES a shard, it also serves that ONE asset's
    /// registration so the fetcher can re-anchor it on its own chain (torrent
    /// model: nodes that touched the vector share-compute the registration —
    /// no whole-chain replication). It probes the same [`AssetChainIndex`] that
    /// backs [`authorizes_shard`](Self::authorizes_shard) and returns a CLONE
    /// of the EARLIEST entry in chain order whose `shard_hashes` lists
    /// `shard_id`. The clone carries `asset_hash`, the
    /// content-bound `state_proof`, and the `StoragePointer::Sharded`
    /// (shard_hashes + placements) — everything the fetcher needs to
    /// independently re-validate and register the same asset.
    ///
    /// Returns `None` when no on-chain asset lists this shard (the serve path
    /// then omits the registration and falls back to bare shard bytes).
    ///
    /// S3.1: the shard→entry lookup is now an O(1) [`AssetChainIndex`] probe
    /// instead of a full-chain scan. The candidate set is unchanged; when more
    /// than one entry lists the same shard the index returns the EARLIEST in
    /// chain order, where the scan returned an arbitrary one (it iterated a
    /// `HashMap`) — same semantics, now deterministic.
    pub async fn registration_for_shard(
        &self,
        shard_id: &[u8; 32],
    ) -> Option<crate::blockchain::block::BlockAssetEntry> {
        let locator = self
            .asset_index
            .read()
            .await
            .locator_for_shard(shard_id)
            .cloned();
        let entry = match locator {
            Some(locator) => self.entry_at(&locator).await,
            None => self.received_entry_for_shard(shard_id).await,
        };
        entry.filter(is_public)
    }

    /// Resolve a locator produced by the [`AssetChainIndex`] to the entry it
    /// names. Returns `None` if the block is no longer held in full.
    pub async fn entry_at(
        &self,
        locator: &AssetEntryLocator,
    ) -> Option<crate::blockchain::block::BlockAssetEntry> {
        self.blocks
            .read()
            .await
            .get(&locator.block_index)
            .and_then(|block| block.entries.get(locator.entry_ix))
            .cloned()
    }

    /// S3.1: every entry recorded for `asset_hash`, in chain order.
    ///
    /// This is the asset's history within this node's container — the per-asset
    /// view S3.2 (lineage) and S3.5 (transfer with provenance) build on.
    /// Locators only; use [`entry_at`](Self::entry_at) or
    /// [`asset_history_entries`](Self::asset_history_entries) to materialize.
    pub async fn asset_history(&self, asset_hash: &[u8; 32]) -> Vec<AssetEntryLocator> {
        self.asset_index
            .read()
            .await
            .asset_history(asset_hash)
            .to_vec()
    }

    /// [`asset_history`](Self::asset_history), materialized to cloned entries.
    ///
    /// Entries whose block is no longer held in full (pruned to a header) are
    /// skipped — the caller gets the history this node can still produce.
    pub async fn asset_history_entries(
        &self,
        asset_hash: &[u8; 32],
    ) -> Vec<crate::blockchain::block::BlockAssetEntry> {
        let locators = self.asset_history(asset_hash).await;
        let blocks = self.blocks.read().await;
        locators
            .iter()
            .filter_map(|loc| {
                blocks
                    .get(&loc.block_index)
                    .and_then(|b| b.entries.get(loc.entry_ix))
                    .cloned()
            })
            .collect()
    }

    /// S3.1: the most recent entry recorded for `asset_hash`, if any.
    pub async fn asset_head(&self, asset_hash: &[u8; 32]) -> Option<AssetEntryLocator> {
        self.asset_index
            .read()
            .await
            .asset_head(asset_hash)
            .cloned()
    }

    /// S3.2/F1 — the `(lineage_id, asset_seq)` this container recognises as
    /// `asset_hash`'s head, for BOTH the local stamp path and the receive
    /// path. This is the single definition of "what must this asset's next
    /// entry succeed?", so the two paths cannot disagree.
    ///
    /// Resolution order:
    /// 1. the indexed head entry, read out of the block that holds it;
    /// 2. failing that, the F1 TOMBSTONE — the asset's high-water mark, which
    ///    survives `prune_to_headers`. Without step 2 a pruned asset reads as
    ///    UNKNOWN, and an unknown asset accepts a fresh `(None, 0)` genesis:
    ///    prune-then-re-root.
    /// 3. genuinely never seen → `Ok(None)`.
    ///
    /// `Err(locator)` means the head is indexed but its block is no longer
    /// held in full — the caller cannot judge lineage and must fail closed.
    ///
    /// Lock discipline: the `asset_index` read guard is released BEFORE
    /// [`entry_at`](Self::entry_at) takes `blocks`, per the documented order
    /// (`blocks → … → asset_index`).
    pub(crate) async fn asset_lineage_head(
        &self,
        asset_hash: &[u8; 32],
    ) -> Result<Option<(String, u64)>, AssetEntryLocator> {
        let (head_locator, high_water) = {
            let index = self.asset_index.read().await;
            (
                index.asset_head(asset_hash).cloned(),
                index.asset_high_water(asset_hash).cloned(),
            )
        };

        if let Some(locator) = head_locator {
            return match self.entry_at(&locator).await {
                Some(head) => Ok(Some((head.lineage_id(), head.asset_seq()))),
                None => Err(locator),
            };
        }

        Ok(high_water.map(|hw| (hw.lineage_id, hw.seq)))
    }

    /// F1 — has this container EVER recorded an entry for `asset_hash`, even
    /// one since pruned away?
    pub async fn has_ever_seen_asset(&self, asset_hash: &[u8; 32]) -> bool {
        self.asset_index
            .read()
            .await
            .has_ever_seen_asset(asset_hash)
    }

    /// Number of distinct assets the index knows about.
    pub async fn indexed_asset_count(&self) -> usize {
        self.asset_index.read().await.asset_count()
    }

    /// Snapshot of the derived per-asset index.
    ///
    /// Exposed so the S3.1 rebuild proof can compare an incrementally
    /// maintained index against one rebuilt from the same blocks.
    pub async fn asset_index_snapshot(&self) -> AssetChainIndex {
        self.asset_index.read().await.clone()
    }
}

#[cfg(test)]
#[path = "tests/lookup.rs"]
mod tests;
