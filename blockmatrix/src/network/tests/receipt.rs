// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use anyhow::Context;

#[test]
fn others_hear_why_but_nothing_of_this_machine() {
    let refused = anyhow!("the invite is for another node");
    assert_eq!(
        for_others(&refused, refused.to_string()),
        refused.to_string()
    );

    let write = |kind: ErrorKind| -> Error {
        let failed: io::Result<()> = Err(kind.into());
        failed
            .context("write /var/lib/ada/.hypermesh/inbox/1.json")
            .unwrap_err()
    };
    let full = write(ErrorKind::StorageFull);
    let no_room = "this node has no room left for it";
    assert_eq!(for_others(&full, full.to_string()), no_room);

    let unreadable = anyhow!("expected value at line 1").context("parse \"/var/lib/ada/grants/1\"");
    for e in [write(ErrorKind::PermissionDenied), unreadable] {
        let said = for_others(&e, format!("{e:#}"));
        assert!(!said.contains("ada"), "{said}");
    }
}
