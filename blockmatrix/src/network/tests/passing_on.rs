// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::network::asset_presenter::tests::{link_to, presenter};

/// The one shard of the asset that the test's node has stored itself.
const OWN: [u8; 32] = [9; 32];

/// What the wish `Which` gets, one answer for each shard.
async fn asked(node: &PassingOn, shards: Vec<[u8; 32]>, further: u8) -> Result<Vec<bool>> {
    let (answer, _) = node.grant(Wish::Which { shards, further }, "r").await?;
    Ok(bincode::deserialize(&answer)?)
}

#[tokio::test]
async fn no_wish_goes_round_in_a_circle() {
    let near = presenter().await;
    let connection = link_to("peer", &near, "net").await;
    let (network, chain) = near.node();
    let node = PassingOn::new(network, chain);
    let shard = ContentHash([1; 32]);
    let cases = [
        (None, [true, true]),
        (Some(0), [false, true]),
        (Some(1), [false, false]),
    ];
    for (passes_on, usable) in cases {
        let (peer, connection) = ("peer".to_string(), connection.clone());
        let source = Source {
            peer,
            connection,
            passes_on,
        };
        node.remember(&[shard], Sources::from([(shard, vec![source])]));
        for (further, usable) in (0..REFLECTORS).zip(usable) {
            let known = node.known(&shard, "r", further);
            assert_eq!(!known.is_empty(), usable, "{passes_on:?}, {further}");
            let itself = node.known(&shard, "peer", further);
            assert!(itself.is_empty(), "nobody gets it from itself");
        }
    }
}

#[tokio::test]
async fn it_looks_only_for_what_it_told_its_peers_of() {
    let near = presenter().await;
    let (network, chain) = near.node();
    let node = PassingOn::new(network, chain);
    let answer = asked(&node, vec![OWN, [2; 32]], 1).await;
    assert_eq!(answer.expect("test: an answer"), [false, false]);
    assert!(node.found.lock().is_empty(), "and has not asked anybody");
    assert!(asked(&node, vec![OWN; SHARDS + 1], 0).await.is_err());
    assert!(asked(&node, vec![OWN], REFLECTORS).await.is_err());
}
