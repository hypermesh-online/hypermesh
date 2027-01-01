use super::*;

#[test]
fn a_record_is_kept_and_remembers_whom_to_release() {
    let dir = tempfile::tempdir().expect("test: folder");
    let records = ShardHolders::in_data_dir(dir.path());
    assert_eq!(records.load("asset").expect("test: no error"), None);
    assert!(records.assets().is_empty());

    let mut holders = Holders::nobody(true, &["h1".into(), "h2".into()]);
    let shard = &mut holders.shards[0];
    shard.given_to("b");
    shard.leave_holder();
    shard.given_to("c");
    records.save("asset", &holders).expect("test: save");
    let read = records
        .load("asset")
        .expect("test: load")
        .expect("test: there");
    assert_eq!(read, holders);
    assert_eq!(read.shards[0].holder.as_deref(), Some("c"));
    assert_eq!(read.shards[0].former, BTreeSet::from(["b".to_string()]));
    assert_eq!(records.assets(), ["asset"]);

    let shard = &mut holders.shards[0];
    shard.leave_holder();
    shard.given_to("b");
    assert_eq!(
        shard.former,
        BTreeSet::from(["c".to_string()]),
        "b keeps it again"
    );
    assert!(records.load("../asset").is_err());
}
