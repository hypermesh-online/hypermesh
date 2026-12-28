// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

#[test]
fn it_replaces_the_file_and_leaves_nothing_else() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let path = dir.path().join("sub").join("file");
    replace_file(&path, b"first").expect("test: create");
    replace_file(&path, b"second").expect("test: replace");
    assert_eq!(std::fs::read(&path).expect("test: read"), b"second");
    let entries = std::fs::read_dir(path.parent().expect("test: parent")).expect("test: list");
    assert_eq!(entries.count(), 1);
}
