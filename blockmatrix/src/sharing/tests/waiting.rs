// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

#[test]
fn an_invite_waits_over_a_restart_until_it_is_forgotten() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let waiting = WaitingInvites::in_data_dir(dir.path());
    assert!(waiting.assets_for("bob").is_empty());
    waiting.keep("bob", "asset", b"first").expect("test: keep");
    waiting.keep("bob", "asset", b"later").expect("test: again");

    let reopened = WaitingInvites::in_data_dir(dir.path());
    assert_eq!(reopened.assets_for("bob"), ["asset"]);
    assert!(reopened.assets_for("eve").is_empty());
    assert!(reopened.holds("bob", "asset") && !reopened.holds("eve", "asset"));
    let kept = std::fs::read(reopened.path("bob", "asset").expect("test: path"));
    assert_eq!(kept.expect("test: file"), b"later");

    reopened.forget("bob", "asset").expect("test: forget");
    reopened.forget("bob", "asset").expect("test: twice");
    assert!(waiting.assets_for("bob").is_empty());
}

#[test]
fn no_name_leaves_the_folder() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let waiting = WaitingInvites::in_data_dir(dir.path());
    assert!(waiting.keep("../bob", "asset", b"").is_err());
    assert!(waiting.keep("bob", "../asset", b"").is_err());
    assert!(waiting.assets_for("..").is_empty());
}
