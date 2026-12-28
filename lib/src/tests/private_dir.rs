// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::private_dir;
use std::os::unix::fs::PermissionsExt;

#[test]
fn a_new_folder_and_an_open_one_are_both_closed_to_others() {
    let root = tempfile::tempdir().expect("test: folder");
    let (new, open) = (root.path().join("a/new"), root.path().join("open"));
    std::fs::create_dir(&open).expect("test: open folder");
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).expect("test: open it");
    for dir in [new, open] {
        private_dir(&dir).expect("test: close it");
        let mode = std::fs::metadata(&dir)
            .expect("test: read")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700, "{}", dir.display());
    }
}
