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
