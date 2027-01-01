// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[test]
fn what_the_earlier_library_signed_is_still_read() {
    let mut lines = include_str!("falcon_1024_by_pqclean.txt").lines();
    let mut next = || lines.next().expect("test: three lines");
    let (public, message, signature) = (next(), next(), next());
    let public = hex::decode(public).expect("test: key");
    let signature = hex::decode(signature).expect("test: signature");
    assert_eq!(check(&public, message.as_bytes(), &signature), Ok(()));
    assert_eq!(
        node_id(&public),
        *blake3::hash(&public).as_bytes(),
        "the ids of nodes are what they were"
    );
    let another = check(&public, b"another message", &signature);
    assert_eq!(another, Err(SignatureError::Wrong));
}

#[test]
fn there_is_one_way_to_write_a_signature() {
    let key = SigningKey::generate();
    let signature = key.sign(b"x").expect("test: sign");
    assert!(is_signed(key.public_key(), b"x", &signature));
    let mut longer = signature.clone();
    longer.push(0);
    let cut = &signature[..signature.len() - 1];
    for other in [&longer[..], cut, &[], &signature[1..]] {
        assert!(!is_signed(key.public_key(), b"x", other));
    }
    let kept = SigningKey::from_parts(key.public_key().into(), key.secret_bytes().into());
    let signature = kept.expect("test: kept").sign(b"y").expect("test: sign");
    assert!(is_signed(key.public_key(), b"y", &signature));
    let anothers = SigningKey::generate();
    assert!(
        SigningKey::from_parts(anothers.public_key().into(), key.secret_bytes().into()).is_err()
    );
}

#[test]
fn a_node_that_changes_its_key_stays_the_same_node() {
    let first = SigningKey::generate();
    let earlier = first.sign(b"earlier").expect("test: sign");
    let second = first.successor(Algorithm::Falcon1024).expect("test: next");
    let third = second.successor(Algorithm::Falcon1024).expect("test: next");
    for key in [&first, &second, &third] {
        assert_eq!(node_id(key.public_key()), node_id(first.public_key()));
        let signature = key.sign(b"now").expect("test: sign");
        assert_eq!(check(key.public_key(), b"now", &signature), Ok(()));
        assert!(follows(key.public_key(), first.public_key()));
    }
    let steps = changes(third.public_key());
    let keys = [first.public_key(), second.public_key(), third.public_key()];
    assert_eq!(steps.len(), 2);
    for (step, keys) in steps.iter().zip(keys.windows(2)) {
        assert_eq!([step.before, step.after], keys);
        assert!(!step.is_of_algorithm() && step.after.ends_with(step.signature));
    }
    assert!(is_signed(first.public_key(), b"earlier", &earlier));
    assert!(!is_signed(third.public_key(), b"earlier", &earlier));
    assert!(was_signed(third.public_key(), b"earlier", &earlier));
    assert!(!was_signed(third.public_key(), b"other", &earlier));
    let later = third.sign(b"later").expect("test: sign");
    assert!(!was_signed(second.public_key(), b"later", &later));
    assert!(!follows(second.public_key(), third.public_key()));
    let kept = SigningKey::from_parts(third.public_key().into(), third.secret_bytes().into());
    assert!(kept.is_ok());
}

#[test]
fn nobody_else_can_name_the_next_key() {
    let (ours, theirs) = (SigningKey::generate(), SigningKey::generate());
    let next = theirs.successor(Algorithm::Falcon1024).expect("test: next");
    // Their next key, behind our first.
    let mut stolen = next.public_key().to_vec();
    stolen[1..=PUBLIC].copy_from_slice(ours.public_key());
    assert_eq!(node_id(&stolen), node_id(ours.public_key()));
    let signature = next.sign(b"x").expect("test: sign");
    assert_eq!(check(&stolen, b"x", &signature), Err(SignatureError::Wrong));
    assert!(!follows(&stolen, ours.public_key()));
    let earlier = ours.sign(b"x").expect("test: sign");
    assert!(!was_signed(&stolen, b"x", &earlier));

    let line = ours.successor(Algorithm::Falcon1024).expect("test: next");
    let signature = line.sign(b"x").expect("test: sign");
    for at in (0..line.public_key().len()).step_by(97) {
        let mut bent = line.public_key().to_vec();
        bent[at] ^= 1;
        assert!(!is_signed(&bent, b"x", &signature), "byte {at}");
    }
    for end in (0..line.public_key().len()).step_by(97) {
        assert!(!is_signed(&line.public_key()[..end], b"x", &signature));
    }
    // A line of one key would be a second way to write it.
    let alone = [&[LINE], ours.public_key()].concat();
    assert!(Line::read(&alone).is_err());
}

#[test]
fn a_line_has_an_end() {
    let mut key = SigningKey::generate();
    for _ in 0..MAX_CHANGES {
        key = key.successor(Algorithm::Falcon1024).expect("test: next");
    }
    let signature = key.sign(b"x").expect("test: sign");
    assert!(is_signed(key.public_key(), b"x", &signature));
    assert!(key.successor(Algorithm::Falcon1024).is_err());
}

#[test]
fn an_algorithm_from_later_is_named_as_such() {
    let key = SigningKey::generate();
    let signature = key.sign(b"x").expect("test: sign");
    let mut later = key.public_key().to_vec();
    later[0] = 0x71;
    let unknown = check(&later, b"x", &signature).expect_err("test: unknown");
    if Algorithm::ALL.len() == 1 {
        assert_eq!(unknown, SignatureError::Unknown(0x71));
        assert_eq!(check_key(&later), Err(SignatureError::Unknown(0x71)));
        assert!(unknown.to_string().contains("a newer one may know it"));
    }
    let mut later = signature;
    later[0] = 0x99;
    let unknown = check(key.public_key(), b"x", &later);
    assert_eq!(unknown, Err(SignatureError::Unknown(0x99)));
}

#[cfg(feature = "trial-algorithm")]
#[test]
fn another_algorithm_takes_over() {
    let first = SigningKey::generate();
    let second = first.successor(Algorithm::Trial).expect("test: next");
    let signature = second.sign(b"x").expect("test: sign");
    assert_eq!(signature[0], 0x71);
    assert!(changes(second.public_key())[0].is_of_algorithm());
    assert!(is_signed(second.public_key(), b"x", &signature));
    assert_eq!(node_id(second.public_key()), node_id(first.public_key()));
    let old = first.sign(b"x").expect("test: sign");
    assert!(!is_signed(second.public_key(), b"x", &old));
    assert!(!is_signed(first.public_key(), b"x", &signature));
}
