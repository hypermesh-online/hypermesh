// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::assets::pipeline::AesKey;

fn handed() -> Handed {
    Handed {
        key: DecryptionKey::Aes(AesKey {
            key: vec![7; 32],
            nonce: vec![9; 12],
        }),
        record: None,
        kept_by: vec![Some("keeper".into()), None],
    }
}

#[test]
fn a_grant_opens_only_for_the_request_it_answers() {
    let (owner, us) = (FalconIdentity::generate(), FalconIdentity::generate());
    let ask = || PendingKey::create(&us, &owner.node_id, "asset").expect("test: request");
    let (first, second) = (ask(), ask());
    let grant = KeyGrant::issue(&owner, first.request(), &handed(), 60).expect("test: grant");

    assert!(second.open(&grant, &owner.public_key).is_err());
    let opened = first.open(&grant, &owner.public_key).expect("test: open");
    assert!(matches!(opened.key, DecryptionKey::Aes(k) if k.key == vec![7; 32]));
    assert_eq!(opened.kept_by, handed().kept_by);
}

#[test]
fn a_grant_that_was_altered_or_came_from_someone_else_is_refused() {
    let (owner, us) = (FalconIdentity::generate(), FalconIdentity::generate());
    let ask = || PendingKey::create(&us, &owner.node_id, "asset").expect("test: request");

    let pending = ask();
    let mut longer =
        KeyGrant::issue(&owner, pending.request(), &handed(), 60).expect("test: grant");
    longer.valid_secs = 6_000;
    assert!(pending.open(&longer, &owner.public_key).is_err());

    let (pending, other) = (ask(), FalconIdentity::generate());
    let theirs = KeyGrant::issue(&other, pending.request(), &handed(), 60).expect("test: grant");
    assert!(pending.open(&theirs, &owner.public_key).is_err());
}

#[test]
fn a_request_is_signed_as_a_whole() {
    let (owner, us) = (FalconIdentity::generate(), FalconIdentity::generate());
    let pending = PendingKey::create(&us, &owner.node_id, "asset").expect("test: request");
    let request = pending.request();
    assert!(request.is_signed_by(&us.public_key));
    assert!(!request.is_signed_by(&owner.public_key));

    let other_asset = KeyRequest {
        asset_id: "other".into(),
        ..request.clone()
    };
    let other_key = KeyRequest {
        one_time_key: PendingKey::create(&us, &owner.node_id, "asset")
            .expect("test: request")
            .request
            .one_time_key,
        ..request.clone()
    };
    assert!(!other_asset.is_signed_by(&us.public_key));
    assert!(!other_key.is_signed_by(&us.public_key));
}
