use super::*;
use crate::network::lending::Lending;

fn shard(seed: u8) -> (ContentHash, Vec<u8>) {
    let data = vec![seed; 4000];
    (ContentHash(*blake3::hash(&data).as_bytes()), data)
}

fn open(dir: &std::path::Path, keep: u64) -> ShardStore {
    let mut lending = Lending::up_to(u64::MAX);
    lending.keep = Duration::from_secs(keep);
    ShardStore::new_with_dir(dir.to_path_buf()).lending(lending)
}

#[tokio::test]
async fn a_shard_is_kept_while_a_peer_asks_for_it() {
    let dir = tempfile::tempdir().expect("test: folder");
    let [(a, data_a), (b, data_b)] = [shard(1), shard(2)];
    let store = open(dir.path(), 3_600);
    for (id, data, peer) in [(a, &data_a, "p"), (a, &data_a, "q"), (b, &data_b, "p")] {
        store.store_for_peer(id, data, peer).expect("test: room");
    }
    assert_eq!(
        store.renew_loans("p", &[a, b, shard(3).0]),
        [true, true, false]
    );
    assert_eq!(
        store.renew_loans("q", &[a, b]),
        [true, false],
        "b is not kept for q"
    );

    store.end_loans_of("p", &[a, b]);
    assert!(
        store.has(&a).await && !store.has(&b).await,
        "q still wants a"
    );
    assert_eq!(store.end_forgotten_loans(), 0);
    drop(store);

    // As if q had last asked two hours ago.
    let list = dir.path().join(format!("{}.for", hex::encode(a.0)));
    std::fs::write(&list, format!("q {}", now() - 7_200)).expect("test: write");
    let store = open(dir.path(), 86_400);
    assert_eq!(store.renew_loans("q", &[a]), [true]);
    assert_eq!(store.end_forgotten_loans(), 0);
    let store = open(dir.path(), 3_600);
    assert_eq!(store.end_forgotten_loans(), 1);
    assert_eq!((store.count().await, store.lent().0), (0, 0));
}

#[tokio::test]
async fn a_lost_or_spoilt_file_can_be_stored_again() {
    let dir = tempfile::tempdir().expect("test: folder");
    let (a, data) = shard(1);
    let store = open(dir.path(), 3_600);
    store.store_for_peer(a, &data, "p").expect("test: room");
    std::fs::remove_file(dir.path().join(hex::encode(a.0))).expect("test: remove");
    assert!(!store.holds(&a));
    assert_eq!(store.renew_loans("p", &[a]), [false]);
    assert_eq!(store.lent().0, 0);
    store.store_for_peer(a, &data, "p").expect("test: room");
    assert_eq!(store.get(&a).await, Some(data.clone()));

    let spoilt = dir.path().join(hex::encode(a.0));
    std::fs::write(&spoilt, vec![0; data.len()]).expect("test: write");
    store.store_for_peer(a, &data, "q").expect("test: room");
    assert_eq!(store.get(&a).await, Some(data));
    assert_eq!(
        store.renew_loans("p", &[a]),
        [true],
        "p's loan is not lost over it"
    );
}
