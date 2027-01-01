// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

#[test]
fn only_the_owner_can_vouch_for_a_key() {
    let owner = FalconIdentity::generate();
    let signed = SignedEncryptionKey::issue(&owner).expect("test: issue");
    assert_eq!(
        signed.verify(&owner.node_id, &owner.public_key),
        Some(owner.kyber_public_key.clone())
    );

    let other = FalconIdentity::generate();
    assert_eq!(signed.verify(&other.node_id, &other.public_key), None);

    let swapped = SignedEncryptionKey {
        kyber_pubkey: hex::encode(&other.kyber_public_key),
        ..signed
    };
    assert_eq!(swapped.verify(&owner.node_id, &owner.public_key), None);
}

#[test]
fn nodes_of_different_ages_understand_each_other() {
    let old: PeerMetadata =
        serde_json::from_str(r#"{"network_id":"n"}"#).expect("test: from an older node");
    assert_eq!(old.network_id, "n");
    assert!(old.encryption_key.is_none());

    let newer: PeerMetadata = serde_json::from_str(r#"{"network_id":"n","added_later":1}"#)
        .expect("test: from a newer node");
    assert_eq!(newer.network_id, "n");
}
