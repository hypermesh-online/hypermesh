// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use crate::assets::core::AssetRegistration;
use crate::blockchain::block::BlockAssetEntry;
use crate::matrix::coordinate::MatrixCoordinate;
use trustchain::proof_of_state::StateProof;

fn coord() -> MatrixCoordinate {
    MatrixCoordinate::new(1, 1, 1).expect("test: valid coordinate")
}

fn entry(tag: u8, pointer: StoragePointer) -> BlockAssetEntry {
    let reg = AssetRegistration::genesis(coord());
    BlockAssetEntry::new_bound([tag; 32], &StateProof::new_for_testing(), pointer, reg)
}

fn sharded(tag: u8, shards: Vec<[u8; 32]>) -> BlockAssetEntry {
    entry(
        tag,
        StoragePointer::Sharded {
            shard_hashes: shards,
            placements: vec![coord()],
        },
    )
}

#[test]
fn multi_asset_block_indexes_every_asset() {
    let block = Block::new(
        1,
        vec![
            entry(0xA1, StoragePointer::Genesis),
            entry(0xA2, StoragePointer::Genesis),
            entry(0xA3, StoragePointer::Genesis),
        ],
        "prev".to_string(),
    );
    let index = AssetChainIndex::rebuild([&block]);

    assert_eq!(index.asset_count(), 3);
    for (ix, tag) in [0xA1u8, 0xA2, 0xA3].iter().enumerate() {
        let history = index.asset_history(&[*tag; 32]);
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].block_index, 1);
        assert_eq!(history[0].entry_ix, ix);
    }
}

#[test]
fn history_is_chain_ordered_regardless_of_index_order() {
    let b1 = Block::new(1, vec![entry(0xB0, StoragePointer::Genesis)], "p".into());
    let b2 = Block::new(2, vec![entry(0xB0, StoragePointer::Genesis)], "p".into());
    let b3 = Block::new(3, vec![entry(0xB0, StoragePointer::Genesis)], "p".into());

    let forward = AssetChainIndex::rebuild([&b1, &b2, &b3]);
    let shuffled = AssetChainIndex::rebuild([&b3, &b1, &b2]);
    assert_eq!(forward, shuffled);

    let history = forward.asset_history(&[0xB0; 32]);
    assert_eq!(
        history.iter().map(|l| l.block_index).collect::<Vec<_>>(),
        vec![1, 2, 3],
    );
    assert_eq!(
        forward.asset_head(&[0xB0; 32]).map(|l| l.block_index),
        Some(3),
    );
}

#[test]
fn shard_lookup_and_removal() {
    let shard = [0x77u8; 32];
    let block = Block::new(1, vec![sharded(0xC1, vec![shard])], "p".into());
    let mut index = AssetChainIndex::rebuild([&block]);

    assert!(index.authorizes_shard(&shard));
    assert!(!index.authorizes_shard(&[0x00; 32]));
    assert_eq!(
        index.locator_for_shard(&shard).map(|l| l.block_index),
        Some(1),
    );

    index.remove_block(1);
    assert!(!index.authorizes_shard(&shard));
    assert!(index.asset_head(&[0xC1; 32]).is_none());
    assert_eq!(index.asset_count(), 0);
}

/// F1 — the tombstone survives what the locators do not.
#[test]
fn remove_block_keeps_the_asset_high_water_tombstone() {
    let asset = [0xE1u8; 32];
    let mut e0 = entry(0xE1, StoragePointer::Genesis);
    e0.set_asset_lineage(None, 0);
    let mut e1 = entry(0xE1, StoragePointer::Genesis);
    e1.set_asset_lineage(Some(e0.lineage_id()), 1);
    let expected_id = e1.lineage_id();

    let b1 = Block::new(1, vec![e0], "p".into());
    let b2 = Block::new(2, vec![e1], b1.hash.clone());
    let mut index = AssetChainIndex::rebuild([&b1, &b2]);

    index.remove_block(1);
    index.remove_block(2);

    // Locators are gone — the index must never name a block the chain no
    // longer holds in full.
    assert!(index.asset_head(&asset).is_none());
    assert!(index.asset_history(&asset).is_empty());
    assert_eq!(index.asset_count(), 0);

    // The asset's IDENTITY is not gone: it stays known at its high water,
    // so a fresh `(None, 0)` root for it can still be refused.
    assert!(index.has_ever_seen_asset(&asset));
    let hw = index.asset_high_water(&asset).expect("test: tombstone");
    assert_eq!(hw.seq, 1, "high water is the furthest seq ever indexed");
    assert_eq!(hw.lineage_id, expected_id);

    // `clear` (chain reseeded from a different root) does drop it.
    index.clear();
    assert!(!index.has_ever_seen_asset(&asset));
}

/// F1 — the tombstone is monotonic and order-insensitive.
#[test]
fn high_water_takes_the_max_regardless_of_arrival_order() {
    let asset = [0xE2u8; 32];
    let mut e0 = entry(0xE2, StoragePointer::Genesis);
    e0.set_asset_lineage(None, 0);
    let mut e1 = entry(0xE2, StoragePointer::Genesis);
    e1.set_asset_lineage(Some(e0.lineage_id()), 1);

    let b1 = Block::new(1, vec![e0], "p".into());
    let b2 = Block::new(2, vec![e1], b1.hash.clone());

    // Out-of-order arrival (received blocks / orphan drains) must not
    // lower the high water.
    let reverse = AssetChainIndex::rebuild([&b2, &b1]);
    assert_eq!(reverse.asset_high_water(&asset).map(|hw| hw.seq), Some(1),);
    // ...and re-indexing is idempotent for the tombstone too.
    let mut again = reverse.clone();
    again.index_block(&b1);
    assert_eq!(again.asset_high_water(&asset).map(|hw| hw.seq), Some(1));
}

#[test]
fn reindexing_the_same_block_is_idempotent() {
    let block = Block::new(1, vec![sharded(0xD1, vec![[0x99; 32]])], "p".into());
    let mut index = AssetChainIndex::new();
    index.index_block(&block);
    let once = index.clone();
    index.index_block(&block);
    assert_eq!(index, once);
    assert_eq!(index.asset_history(&[0xD1; 32]).len(), 1);
}
