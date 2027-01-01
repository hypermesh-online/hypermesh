// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::network::asset_presenter::tests::{link_to, presenter};

/// The one shard of the asset that the test's node has stored itself.
const OWN: [u8; 32] = [9; 32];

/// What the wish `Which` gets, one answer for each shard.
async fn asked(node: &PassingOn, shards: Vec<[u8; 32]>, further: u8) -> Result<Vec<bool>> {
    let answer = node.grant(Wish::Which { shards, further }, "r").await?;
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
        (Route::Direct, [true, true]),
        (Route::Anybody { further: 0 }, [false, true]),
        (Route::Anybody { further: 1 }, [false, false]),
    ];
    for (route, usable) in cases {
        let (peer, connection) = ("peer".to_string(), connection.clone());
        let source = Source {
            peer,
            connection,
            route: route.clone(),
        };
        node.remember(&[shard], Sources::from([(shard, vec![source])]));
        for (further, usable) in (0..REFLECTORS).zip(usable) {
            let known = node.known(&shard, "r", further);
            assert_eq!(!known.is_empty(), usable, "{route:?}, {further}");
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

#[tokio::test]
async fn it_reaches_the_nodes_it_is_linked_to() {
    let near = presenter().await;
    let _keeper = link_to("keeper", &near, "net").await;
    let (network, chain) = near.node();
    let node = PassingOn::new(network, chain);
    for (asker, wanted, reached) in [
        ("r", "keeper", true),
        ("r", "somebody else", false),
        ("keeper", "keeper", false),
    ] {
        let wish = Wish::Reaches {
            node: wanted.into(),
            further: 0,
        };
        let answer = node.grant(wish, asker).await.expect("test: an answer");
        let answer: bool = bincode::deserialize(&answer).expect("test: a bool");
        assert_eq!(answer, reached, "{asker} asks for {wanted}");
    }
}
