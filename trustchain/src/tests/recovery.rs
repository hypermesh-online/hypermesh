// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[test]
fn every_node_gets_a_secret_of_its_own_and_keeps_it() {
    let (one, two) = (tempfile::tempdir(), tempfile::tempdir());
    let (one, two) = (one.expect("test: folder"), two.expect("test: folder"));
    let (first, made) = recovery_secret(one.path()).expect("test: make");
    assert!(made && first.len() == 64);
    let (again, made) = recovery_secret(one.path()).expect("test: read");
    assert!(!made);
    assert_eq!(first, again);
    let (other, _) = recovery_secret(two.path()).expect("test: another node");
    assert_ne!(first, other);
}

#[test]
fn the_commitment_depends_on_the_secret_and_on_the_node() {
    let of = |secret, node| compute_recovery_commitment(secret, node).expect("test: commitment");
    assert_eq!(of("s", "n"), of("s", "n"));
    assert_ne!(of("s", "n"), of("t", "n"));
    assert_ne!(of("s", "n"), of("s", "m"));
}

#[test]
fn an_empty_secret_file_is_refused() {
    let dir = tempfile::tempdir().expect("test: folder");
    std::fs::write(dir.path().join(RECOVERY_SECRET_FILE), "\n").expect("test: write");
    assert!(recovery_secret(dir.path()).is_err());
}
