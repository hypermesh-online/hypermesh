use super::*;
use hypermesh_lib::sign::{Algorithm, SigningKey};

#[test]
fn an_older_key_is_refused_once_a_newer_one_was_seen() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let open = || KnownKeys::in_data_dir(dir.path()).expect("test: open");
    let next = |key: &SigningKey| key.successor(Algorithm::Falcon1024).expect("test: next");
    let first = SigningKey::generate();
    let second = next(&first);
    let (third, anothers) = (next(&second), next(&first));

    let known = open();
    known.take("a", first.public_key()).expect("test: first");
    assert!(!dir.path().join("known_keys.json").exists());
    known.take("a", second.public_key()).expect("test: second");
    known.take("a", second.public_key()).expect("test: again");

    let known = open();
    for old in [&first, &anothers] {
        let refused = known.take("a", old.public_key()).expect_err("test: old");
        assert!(refused.to_string().contains("changed its key"));
        known.take("b", old.public_key()).expect("test: of another");
    }
    known.take("a", third.public_key()).expect("test: third");
    assert!(open().take("a", second.public_key()).is_err());
}

#[test]
fn a_damaged_list_is_an_error() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    std::fs::write(dir.path().join("known_keys.json"), b"{").expect("test: write");
    assert!(KnownKeys::in_data_dir(dir.path()).is_err());
}
