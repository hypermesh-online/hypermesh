// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::assets::pipeline::AesKey;
use crate::identity::FalconIdentity;

const ASSET: &str = "asset";

struct Node {
    desk: KeyDesk,
    identity: FalconIdentity,
    _dir: tempfile::TempDir,
}

fn node() -> Node {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let desk = KeyDesk::new(dir.path(), "node");
    Node {
        identity: desk.keys.identity().expect("test: identity"),
        desk,
        _dir: dir,
    }
}

fn map(key_envelope: Option<super::super::key_wrap::KeyEnvelope>) -> ShardMap {
    ShardMap {
        asset_id: ASSET.into(),
        name: None,
        shard_hashes: Vec::new(),
        key_envelope,
        key_owner: None,
        kept_by: Vec::new(),
        shard_count: 0,
        original_size: 0,
        shard_metadata: Vec::new(),
    }
}

/// A node that stored an encrypted asset.
fn owner() -> Node {
    let node = node();
    let key = DecryptionKey::Aes(AesKey {
        key: vec![7; 32],
        nonce: vec![9; 12],
    });
    let sealed = node.desk.keys.seal(&key).expect("test: seal");
    let maps = &node.desk.maps;
    maps.save_map(&map(Some(sealed))).expect("test: save map");
    node
}

/// What `owner` answers when `peer` is connected to it.
async fn answered(owner: &Node, peer: &FalconIdentity, request: KeyRequest) -> Result<Answer> {
    let reply = owner
        .desk
        .answer(&request, None, &peer.node_id, &peer.public_key);
    Ok(Answer {
        reply,
        owner_pubkey: owner.identity.public_key.clone(),
    })
}

#[tokio::test]
async fn a_lent_key_is_used_until_it_expires_and_then_asked_for_again() {
    let (owner, us) = (owner(), node());
    let shared = ShardMap {
        key_owner: Some(owner.identity.node_id.clone()),
        ..map(None)
    };
    let ask = |request| answered(&owner, &us.identity, request);
    let unreachable = |_| async { Err(anyhow!("away")) };

    let grants = &owner.desk;
    grants
        .allow(ASSET, &us.identity.node_id, 2)
        .expect("test: allow");
    let key = us.desk.key_for(&shared, ask).await.expect("test: borrow");
    assert!(matches!(key, Some(DecryptionKey::Aes(k)) if k.key == vec![7; 32]));
    let held = us.desk.key_for(&shared, unreachable).await;
    assert!(held.expect("test: held").is_some());

    tokio::time::sleep(Duration::from_millis(2_100)).await;
    assert!(us.desk.key_for(&shared, unreachable).await.is_err());
    assert!(us.desk.key_for(&shared, ask).await.is_ok(), "renewed");

    tokio::time::sleep(Duration::from_millis(2_100)).await;
    assert!(grants
        .revoke(ASSET, &us.identity.node_id)
        .expect("test: revoke"));
    let refused = us.desk.key_for(&shared, ask).await;
    let why = refused.expect_err("test: refused").to_string();
    assert!(why.contains("not shared"), "{why}");
}

#[tokio::test]
async fn a_key_is_handed_only_to_the_node_it_was_shared_with() {
    let (owner, us, eve) = (owner(), node(), node());
    owner
        .desk
        .allow(ASSET, &us.identity.node_id, 60)
        .expect("test: allow");
    let granted = |request: &KeyRequest, peer: &FalconIdentity| {
        let reply = owner
            .desk
            .answer(request, None, &peer.node_id, &peer.public_key);
        matches!(reply, KeyReply::Granted(_))
    };
    let request = |from: &Node, to: &str| {
        let pending = PendingKey::create(&from.identity, to, ASSET).expect("test: request");
        pending.request().clone()
    };
    let to = &owner.identity.node_id;

    assert!(granted(&request(&us, to), &us.identity));
    assert!(!granted(&request(&eve, to), &eve.identity), "not shared");
    assert!(!granted(&request(&us, to), &eve.identity), "passed on");
    let elsewhere = request(&us, &eve.identity.node_id);
    assert!(!granted(&elsewhere, &us.identity), "meant for another");
    let mut forged = request(&eve, to);
    forged.recipient = us.identity.node_id.clone();
    assert!(!granted(&forged, &us.identity), "not our signature");
}

#[tokio::test]
async fn our_own_assets_and_cleartext_ones_need_no_asking() {
    let owner = owner();
    let nobody = |_| async { Err(anyhow!("must not be asked")) };
    let ours = owner.desk.maps.load_map(ASSET).expect("test: map");
    let key = owner.desk.key_for(&ours, nobody).await;
    assert!(key.expect("test: ours").is_some());
    let none = owner.desk.key_for(&map(None), nobody).await;
    assert!(none.expect("test: cleartext").is_none());
}
