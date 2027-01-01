// Copyright © 2027 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::network::asset_presenter::tests::{link_to, presenter};
use crate::network::message_handlers::TAG_SHARD_FETCH;
use crate::network::MAX_PEER_MESSAGE_BYTES;
use tokio::time::timeout;

#[tokio::test]
async fn only_the_nodes_that_keep_a_shard_are_asked_for_it() {
    let near = presenter().await;
    let (network, _) = near.node();
    let keeper = link_to("keeper", &near, "net").await;
    let stranger = link_to("stranger", &near, "net").await;
    let data = b"sealed".to_vec();
    let shard = ContentHash(*blake3::hash(&data).as_bytes());

    let serve = async {
        let mut stream = keeper.accept_stream().await.expect("test: stream");
        let asked = stream.receive_limited(MAX_PEER_MESSAGE_BYTES).await;
        let asked = asked.expect("test: question");
        assert_eq!((asked[0], &asked[1..33]), (TAG_SHARD_FETCH, &shard.0[..]));
        stream.send(&data).await.expect("test: answer");
    };
    let (found, ()) = tokio::join!(network.get_kept(shard, &["keeper"], 2), serve);
    assert_eq!(found.expect("test: found").data, data);

    let without = network.get_kept(shard, &["somebody else"], 0).await;
    assert!(without.is_err());
    let heard = timeout(Duration::from_millis(200), stranger.accept_stream()).await;
    assert!(heard.is_err(), "the stranger was asked something");
}
