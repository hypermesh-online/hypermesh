// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::assets::core::{
    ApplicationDomain, AssetData, AssetRegistration, BaseSystemType, NetworkScope, NodeFingerprint,
};
use crate::identity::FalconIdentity;
use crate::matrix::coordinate::MatrixCoordinate;
use std::sync::Arc;
use trustchain::proof_of_state::StateProof;

fn application() -> AssetCategory {
    AssetCategory::Application(ApplicationDomain {
        domain_name: "Test".into(),
        domain_hash: [1; 32],
    })
}

fn sharded() -> StoragePointer {
    StoragePointer::Sharded {
        shard_hashes: vec![[9; 32]],
        placements: vec![],
    }
}

fn entry(
    asset: u8,
    author: &str,
    storage: StoragePointer,
    category: AssetCategory,
) -> BlockAssetEntry {
    let data = AssetData {
        config: vec![],
        definition: vec![asset],
        metadata: vec![],
    };
    let registration = AssetRegistration::from_asset_data(&data, NetworkScope::Global, category);
    let mut proof = StateProof::new_for_testing();
    proof.stake_proof.stake_holder_id = author.to_string();
    BlockAssetEntry::new_bound([asset; 32], &proof, storage, registration)
}

/// A signing node's chain, and the node's id.
fn node() -> (NodeBlockchain, String) {
    let identity = FalconIdentity::generate();
    let node_id = identity.node_id.clone();
    let coordinate = MatrixCoordinate::new(1, 2, 3).expect("test: coordinate");
    let chain = NodeBlockchain::new(coordinate).with_signer(Arc::new(identity));
    (chain, node_id)
}

#[tokio::test]
async fn only_what_was_meant_for_others_is_presented() {
    let (chain, us) = node();
    let cpu = AssetCategory::BaseSystem(BaseSystemType::Cpu);
    let message = StoragePointer::Local {
        path: "{\"body\":\"for one reader\"}".into(),
    };
    let cases = [
        ("a stored asset", sharded(), application(), true),
        (
            "an application asset",
            StoragePointer::Genesis,
            application(),
            true,
        ),
        ("this machine's CPU", StoragePointer::Genesis, cpu, false),
        ("a message", message, application(), false),
    ];
    for (n, (what, storage, category, shown)) in (10u8..).zip(cases) {
        let added = chain.add_block(vec![entry(n, &us, storage, category)]);
        added.await.expect("test: add");
        let presented = chain.presentable_chain(&[n; 32], &us).await;
        assert_eq!(presented.is_some(), shown, "{what}");
    }
}

#[tokio::test]
async fn a_private_asset_is_shown_to_nobody_and_handed_over_by_its_owner_only() {
    let (ours, us) = node();
    let (theirs, them) = node();
    let mut private = entry(7, &us, sharded(), application());
    private.registration.network_scope = NetworkScope::Private(NodeFingerprint([1; 32]));
    ours.add_block(vec![private]).await.expect("test: add");
    assert!(ours.presentable_chain(&[7; 32], &us).await.is_none());
    assert!(ours.registration_for_shard(&[9; 32]).await.is_none());

    let handed = ours.private_chain(&[7; 32], &us).await;
    let accepted = theirs.accept_asset_chain(handed.expect("test: the record"));
    accepted.await.expect("test: accepted");
    assert!(theirs.received_asset_head(&[7; 32]).await.is_some());
    // Whom it was shared with says nothing of it to others.
    assert!(theirs.presentable_chain(&[7; 32], &them).await.is_none());
    assert!(theirs.private_chain(&[7; 32], &them).await.is_none());
    assert!(!theirs.authorizes_shard(&[9; 32]).await);
}

#[tokio::test]
async fn a_peer_accepts_what_is_presented_and_serves_its_shards() {
    let (ours, us) = node();
    let (theirs, them) = node();
    let added = ours.add_block(vec![entry(7, &us, sharded(), application())]);
    added.await.expect("test: add");
    assert!(ours
        .asset_heads(Presents::Own)
        .await
        .contains(&([7; 32], 0)));

    let presented = ours.presentable_chain(&[7; 32], &us).await;
    let presented = presented.expect("test: presentable");
    assert!(!theirs.authorizes_shard(&[9; 32]).await);
    let accepted = theirs.accept_asset_chain(presented).await;
    accepted.expect("test: accepted");
    assert!(theirs.authorizes_shard(&[9; 32]).await);

    // Only a reflector passes it on.
    let asset = ([7; 32], 0);
    assert!(!theirs.asset_heads(Presents::Own).await.contains(&asset));
    let relayed = theirs.asset_heads(Presents::OwnAndReceived).await;
    assert!(relayed.contains(&asset));
    assert!(theirs.presentable_chain(&[7; 32], &them).await.is_some());
}

#[tokio::test]
async fn assets_are_presented_in_the_order_of_their_newest_entries() {
    let (ours, us) = node();
    let (reflector, _) = node();
    let mut written: Vec<[u8; 32]> = (20..40u8).rev().map(|n| [n; 32]).collect();
    // The first one again: a new version, which needs what came in between
    written.push(written[0]);
    for asset in &written {
        let added = ours.add_block(vec![entry(asset[0], &us, sharded(), application())]);
        added.await.expect("test: add");
    }
    written.remove(0);
    let order = |heads: Vec<([u8; 32], u64)>| {
        let assets = heads.into_iter().map(|(asset, _)| asset);
        assets
            .filter(|asset| written.contains(asset))
            .collect::<Vec<_>>()
    };
    assert_eq!(order(ours.asset_heads(Presents::Own).await), written);

    for asset in written.iter().rev() {
        let presented = ours.presentable_chain(asset, &us).await;
        let accepted = reflector.accept_asset_chain(presented.expect("test: presentable"));
        accepted.await.expect("test: accepted");
    }
    let relayed = reflector.asset_heads(Presents::OwnAndReceived).await;
    assert_eq!(order(relayed), written);
}

#[tokio::test]
async fn a_registration_copied_from_another_node_is_not_presented() {
    let (chain, us) = node();
    let added = chain.add_block(vec![entry(7, "its-owner", sharded(), application())]);
    added.await.expect("test: add");
    assert!(chain.presentable_chain(&[7; 32], &us).await.is_none());
}
