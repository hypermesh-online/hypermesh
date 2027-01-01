// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::assets::core::AssetRegistration;
use crate::blockchain::block::{BlockAssetEntry, StoragePointer};
use crate::blockchain::PresentedAssetChain;
use crate::identity::FalconIdentity;
use crate::matrix::coordinate::MatrixCoordinate;
use trustchain::proof_of_state::StateProof;

fn entry(author: &FalconIdentity, asset: [u8; 32]) -> BlockAssetEntry {
    let coordinate = MatrixCoordinate::new(1, 1, 1).expect("test: coordinate");
    let mut proof = StateProof::new_for_testing();
    proof.stake_proof.stake_holder_id = author.node_id.clone();
    let storage = StoragePointer::Sharded {
        shard_hashes: vec![[3; 32]],
        placements: vec![],
    };
    let registration = AssetRegistration::genesis(coordinate);
    BlockAssetEntry::new_bound(asset, &proof, storage, registration)
}

async fn lacks(
    node: &NodeBlockchain,
    files: &ReceivedChainFiles,
    chains: &[ChainHead],
) -> Vec<bool> {
    let question = bincode::serialize(chains).expect("test: question");
    let answer = answer(&question, node, files).await;
    bincode::deserialize(&answer.expect("test: answer")).expect("test: decodes")
}

#[tokio::test]
async fn only_what_was_received_and_kept_counts_as_here() {
    let folder = tempfile::tempdir().expect("test: folder");
    let files = ReceivedChainFiles::new(folder.path().join("received"));
    let me = std::sync::Arc::new(FalconIdentity::generate());
    let coordinate = MatrixCoordinate::new(0, 0, 0).expect("test: coordinate");
    let node = NodeBlockchain::new(coordinate).with_signer(me.clone());

    let theirs = FalconIdentity::generate();
    let mut received = entry(&theirs, [1; 32]);
    received.set_asset_lineage(None, 0);
    received.sign_proof(&theirs).expect("test: sign");
    let head = |asset, newest| ChainHead { asset, newest };
    let known = head([1; 32], received.proof_hash);
    let chain = PresentedAssetChain::new([1; 32], vec![received]);
    node.accept_asset_chain(chain).await.expect("test: accept");
    assert_eq!(lacks(&node, &files, &[known]).await, [true], "not on disk");

    files.keep(&node, [1; 32]).await.expect("test: keep");
    let newer = head([1; 32], [8; 32]);
    assert_eq!(lacks(&node, &files, &[newer, known]).await, [true, false]);

    // An asset of its own is not given away to somebody who guesses its id.
    let own = entry(&me, [2; 32]);
    let own_head = head([2; 32], own.proof_hash);
    node.add_block(vec![own]).await.expect("test: add");
    let unknown = head([4; 32], [4; 32]);
    assert_eq!(
        lacks(&node, &files, &[own_head, unknown]).await,
        [true, true]
    );
}

#[tokio::test]
async fn a_question_about_too_many_or_none_at_all_is_not_answered() {
    let files = ReceivedChainFiles::new(std::path::PathBuf::new());
    let node = NodeBlockchain::new(MatrixCoordinate::new(0, 0, 0).expect("test: coordinate"));
    let chain = ChainHead {
        asset: [0; 32],
        newest: [0; 32],
    };
    let many = bincode::serialize(&vec![chain; CHAINS + 1]).expect("test: question");
    assert!(many.len() < 1024 * 1024);
    assert!(answer(&many, &node, &files).await.is_err());
    // Claims to name more chains than there are bytes.
    let boast = u64::MAX.to_le_bytes();
    assert!(answer(&boast, &node, &files).await.is_err());
}
