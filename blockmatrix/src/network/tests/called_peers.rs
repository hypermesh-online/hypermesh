// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

fn at(port: u16) -> SocketAddr {
    SocketAddr::from(([0xfd00, 0, 0, 0, 0, 0, 0, 1], port))
}

#[test]
fn a_call_counts_in_its_own_network_and_mode() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let open = |network: &str, mode| {
        CalledPeers::in_data_dir(dir.path(), network, mode).expect("test: open")
    };
    let home = open("home", PrivacyMode::PRIVATE);
    home.add(at(1), Some("b")).expect("test: add");
    assert!(open("home", PrivacyMode::PUBLIC).list().is_empty());

    let work = open("work", PrivacyMode::PRIVATE);
    assert!(work.list().is_empty());
    work.add(at(1), Some("b")).expect("test: add");
    work.remove(|_, node_id| node_id == Some("b"))
        .expect("test: remove");
    let calls = open("home", PrivacyMode::PRIVATE).list();
    assert_eq!(calls, [(at(1), Some("b".to_string()))]);
}

#[test]
fn a_peer_is_called_at_its_newest_address_only() {
    let calls = CalledPeers::default();
    assert!(calls.add(at(1), None).expect("test: add").is_empty());
    assert!(calls.waits_for_anybody(at(1)));
    calls.add(at(1), Some("b")).expect("test: add");
    calls.add(at(1), None).expect("test: add");
    assert!(!calls.waits_for_anybody(at(1)), "b answered there");
    assert_eq!(calls.add(at(2), Some("b")).expect("test: add"), [at(1)]);
    assert_eq!(calls.list(), [(at(2), Some("b".to_string()))]);
}
