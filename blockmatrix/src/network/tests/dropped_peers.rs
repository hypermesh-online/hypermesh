use super::*;

#[test]
fn a_dropped_peer_stays_dropped_after_a_restart() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let open = || DroppedPeers::in_data_dir(dir.path()).expect("test: open");
    let dropped = open();
    dropped.add("a").expect("test: add");
    dropped.add("b").expect("test: add");
    dropped.remove("a").expect("test: remove");
    assert_eq!(open().list(), ["b"]);
    assert!(open().contains("b") && !open().contains("a"));
}

#[test]
fn a_damaged_list_is_an_error() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    std::fs::write(dir.path().join("dropped_peers.json"), b"[").expect("test: write");
    assert!(DroppedPeers::in_data_dir(dir.path()).is_err());
}
