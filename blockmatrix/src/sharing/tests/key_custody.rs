// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::assets::pipeline::AesKey;

fn asset_key() -> DecryptionKey {
    DecryptionKey::Aes(AesKey {
        key: vec![7; 32],
        nonce: vec![9; 12],
    })
}

fn is_asset_key(key: &DecryptionKey) -> bool {
    matches!(key, DecryptionKey::Aes(k) if k.key == vec![7; 32])
}

#[test]
fn keys_wrapped_for_the_former_identity_still_open() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let custody = KeyCustody::new(dir.path(), "node");
    let sealed = custody.seal(&asset_key()).expect("test: seal");
    assert!(is_asset_key(&custody.open(&sealed).expect("test: open")));

    let former = FalconIdentity::load_or_create(&dir.path().join("node").join("identity"))
        .expect("test: former identity");
    let old = KeyEnvelope::wrap_for(&asset_key(), &former.kyber_public_key).expect("test: wrap");
    assert!(is_asset_key(&custody.open(&old).expect("test: open old")));
}

#[test]
fn a_key_wrapped_for_someone_else_does_not_open() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let custody = KeyCustody::new(dir.path(), "node");
    let other = FalconIdentity::generate();
    let theirs = KeyEnvelope::wrap_for(&asset_key(), &other.kyber_public_key).expect("test: wrap");
    assert!(custody.open(&theirs).is_err());
    assert!(
        !dir.path().join("node").exists(),
        "opening must not create a second identity"
    );
}

#[test]
fn only_the_node_itself_can_tell_what_a_private_asset_is_by_its_id() {
    let dirs = [0; 2].map(|_| tempfile::tempdir().expect("test: tempdir"));
    let [ours, theirs] = [0, 1].map(|i: usize| KeyCustody::new(dirs[i].path(), "node"));
    let id = |keys: &KeyCustody, private| keys.asset_id(b"content", private).expect("test: id");
    assert_eq!(id(&ours, false), *blake3::hash(b"content").as_bytes());
    assert_eq!(id(&ours, false), id(&theirs, false));
    assert_eq!(id(&ours, true), id(&ours, true));
    assert_ne!(id(&ours, true), id(&theirs, true));
    assert_ne!(id(&ours, true), id(&ours, false));
}
