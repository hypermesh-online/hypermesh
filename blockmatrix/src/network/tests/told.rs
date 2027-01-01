// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

const ASSET: [u8; 32] = [7; 32];

fn linked(peers: &[(&str, &str)]) -> HashMap<String, String> {
    let owned = peers.iter().map(|(a, b)| (a.to_string(), b.to_string()));
    owned.collect()
}

#[test]
fn a_peer_knows_what_it_took_on_this_connection_and_not_what_it_refused() {
    let told = Told::default();
    let peers = ["takes".to_string(), "refuses".into(), "silent".into()];
    let all = linked(&[("takes", "1"), ("refuses", "2"), ("silent", "3")]);
    told.only(&all);
    told.note("takes", ASSET, 4, true, &Receipt::Accepted);
    let full = Receipt::Refused("full".into());
    told.note("refuses", ASSET, 4, true, &full);
    assert_eq!(told.who_knows(&peers, &ASSET, 4), (1, 1));
    assert_eq!(told.who_knows(&peers, &ASSET, 5), (0, 3), "a newer entry");
    let unlisted = told.unlisted();
    assert_eq!((unlisted.len(), unlisted[0].assets), (1, 1));
    assert_eq!(unlisted[0].why, "full");

    // Someone else's asset is not one that others miss at us.
    told.note("silent", [8; 32], 0, false, &full);
    assert_eq!(told.unlisted().len(), 1);

    told.only(&all);
    assert!(told.knows_about("takes", &ASSET, 4), "still linked");
    told.only(&linked(&[("takes", "9")]));
    assert!(!told.knows_about("takes", &ASSET, 4), "linked anew");
    assert!(told.unlisted().is_empty(), "the other is gone");
}
