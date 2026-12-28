// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

#[test]
fn a_share_is_for_one_asset_and_one_node_until_revoked() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let grants = Grants::in_data_dir(dir.path());
    grants.allow("asset", "bob", 60).expect("test: allow");

    let reopened = Grants::in_data_dir(dir.path());
    assert_eq!(reopened.valid_secs("asset", "bob"), Some(60));
    assert_eq!(reopened.valid_secs("asset", "eve"), None);
    assert_eq!(reopened.valid_secs("other", "bob"), None);

    assert!(reopened.revoke("asset", "bob").expect("test: revoke"));
    assert!(!reopened.revoke("asset", "bob").expect("test: again"));
    assert_eq!(grants.valid_secs("asset", "bob"), None);
}

#[test]
fn names_from_peers_cannot_leave_the_folder() {
    let dir = tempfile::tempdir().expect("test: tempdir");
    let grants = Grants::in_data_dir(dir.path());
    assert!(grants.allow("../asset", "bob", 60).is_err());
    assert!(grants.allow("asset", "../../bob", 60).is_err());
    assert_eq!(grants.valid_secs("..", "bob"), None);
}
