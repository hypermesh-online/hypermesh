// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[test]
fn a_folder_belongs_to_one_node_at_a_time() {
    let folder = tempfile::tempdir().expect("test: a folder");
    let take = || FolderLock::take(folder.path()).expect("test: the folder can be locked");

    assert!(!FolderLock::is_held(folder.path()));
    let first = take().expect("test: the first has it");
    assert!(take().is_none());
    assert!(FolderLock::is_held(folder.path()));
    let socket = FolderLock::socket(folder.path()).expect("test: it says where it answers");
    assert_eq!(socket, IpcClient::new().socket_path());
    assert!(in_use(folder.path())
        .to_string()
        .contains("does not answer at"));

    drop(first);
    // A program that another test starts has the file open too, until it runs.
    let is_free = |_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        !FolderLock::is_held(folder.path())
    };
    assert!((0..300).any(is_free));
    assert!(take().is_some());
}
