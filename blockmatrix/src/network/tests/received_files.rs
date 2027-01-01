// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::blockchain::block::{BlockAssetEntry, StoragePointer};
use crate::identity::FalconIdentity;
use crate::matrix::coordinate::MatrixCoordinate;
use trustchain::proof_of_state::StateProof;

fn chain_of(author: &FalconIdentity, asset: [u8; 32]) -> PresentedAssetChain {
    let coordinate = MatrixCoordinate::new(1, 1, 1).expect("test: coordinate");
    let mut proof = StateProof::new_for_testing();
    proof.stake_proof.stake_holder_id = author.node_id.clone();
    let storage = StoragePointer::Sharded {
        shard_hashes: vec![[3; 32]],
        placements: vec![],
    };
    let registration = crate::assets::core::AssetRegistration::genesis(coordinate);
    let mut entry = BlockAssetEntry::new_bound(asset, &proof, storage, registration);
    entry.set_asset_lineage(None, 0);
    entry.sign_proof(author).expect("test: sign");
    PresentedAssetChain::new(asset, vec![entry])
}

fn node() -> NodeBlockchain {
    NodeBlockchain::new(MatrixCoordinate::new(0, 0, 0).expect("test: coordinate"))
}

#[tokio::test]
async fn received_chains_survive_a_restart_and_altered_ones_do_not() {
    let folder = tempfile::tempdir().expect("test: folder");
    let dir = folder.path().join("received");
    let author = FalconIdentity::generate();
    let before = node();
    for asset in [[1; 32], [2; 32]] {
        let accepted = before.accept_asset_chain(chain_of(&author, asset)).await;
        accepted.expect("test: accepted");
    }
    let files = ReceivedChainFiles::new(dir.clone());
    for asset in [[1; 32], [2; 32]] {
        files.keep(&before, asset).await.expect("test: keep");
    }

    // Someone claims the second asset for another node.
    let path = dir.join(format!("{}.json", hex::encode([2; 32])));
    let kept = std::fs::read_to_string(&path).expect("test: read");
    let altered = kept.replace(&author.node_id, &"0".repeat(64));
    assert_ne!(kept, altered);
    std::fs::write(&path, altered).expect("test: alter");

    let after = node();
    ReceivedChainFiles::new(dir).load(&after).await;
    assert_eq!(after.received_asset_hashes().await, vec![[1; 32]]);
    assert!(after.authorizes_shard(&[3; 32]).await);
}
