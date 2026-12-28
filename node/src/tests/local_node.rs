// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[tokio::test]
async fn a_folder_belongs_to_one_node_at_a_time() {
    let folder = tempfile::tempdir().expect("test: a folder");
    let take = |wait| FolderLock::take(folder.path(), Duration::from_millis(wait));

    assert!(!FolderLock::is_held(folder.path()));
    let first = take(0).await.expect("test: the first has it");
    let refused = take(0).await.err().expect("test: the second has not");
    assert!(refused.to_string().contains("does not answer at"));
    assert!(FolderLock::is_held(folder.path()));
    let socket = FolderLock::socket(folder.path()).expect("test: it says where it answers");
    assert_eq!(socket, IpcClient::new().socket_path());

    // One that is being stopped is waited for.
    let stopping = async {
        tokio::time::sleep(Duration::from_millis(150)).await;
        drop(first);
    };
    let ((), next) = tokio::join!(stopping, take(5_000));
    assert!(next.is_ok());
    drop(next);
    assert!(!FolderLock::is_held(folder.path()));
}
