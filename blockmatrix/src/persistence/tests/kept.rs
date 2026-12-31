// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

#[test]
fn a_change_that_does_not_get_into_the_file_does_not_count() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let file = dir.path().join("list.json");
    let list: Kept<Vec<u8>> = Kept::in_file(file.clone()).expect("test: open");
    let add = |list: &Kept<Vec<u8>>| {
        list.change(|list| {
            list.push(7);
            true
        })
    };
    std::fs::create_dir(&file).expect("test: a folder in its place");
    assert!(add(&list).is_err());
    assert!(list.read(Vec::is_empty));

    std::fs::remove_dir(&file).expect("test: make room");
    add(&list).expect("test: add");
    let after_a_restart: Kept<Vec<u8>> = Kept::in_file(file).expect("test: open");
    assert_eq!(after_a_restart.read(Clone::clone), [7]);
}
