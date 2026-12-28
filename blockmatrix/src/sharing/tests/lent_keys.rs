// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

fn envelope() -> KeyEnvelope {
    KeyEnvelope {
        encrypted_key: vec![1],
        key_kem_ciphertext: vec![2],
    }
}

#[test]
fn a_key_is_deleted_once_it_expires() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let lent = LentKeys::in_data_dir(dir.path());
    let on_disk = |asset: &str| lent.path(asset).expect("test: path").exists();
    lent.expire(0); // Before anything was lent.
    for (asset, expires_at) in [("asked", 100), ("forgotten", 100), ("later", 200)] {
        lent.put(asset, envelope(), expires_at).expect("test: put");
    }

    assert!(lent.get("asked", 99).is_some());
    assert!(lent.get("asked", 100).is_none());
    assert!(!on_disk("asked"));

    lent.expire(100);
    assert!(!on_disk("forgotten"));
    assert!(lent.get("later", 100).is_some());
}
