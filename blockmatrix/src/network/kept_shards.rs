// Copyright © 2027 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Gets the shards of a private asset from the nodes that its map names, and asks nobody else:
//! that there is such an asset is no other node's business.
//!
//! A node that is not linked to them asks its peers who is. A reflector then gets the shard from
//! there, and sees no more than sealed bytes.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Result};
use futures::future::join_all;
use hypermesh_lib::ContentHash;

use super::passing_on::Wish;
use super::shard_search::{get_from, FoundShard, Route, Source};
use super::NetworkManager;

/// How long a peer may take to say whether it reaches a node, for each reflector on the way.
const ANSWER_WITHIN: Duration = Duration::from_secs(4);

impl NetworkManager {
    /// Get `shard` from one of the nodes `keepers`, by way of no more than `reflectors`.
    pub(crate) async fn get_kept(
        &self,
        shard: ContentHash,
        keepers: &[&str],
        reflectors: u8,
    ) -> Result<FoundShard> {
        let mut linked = Vec::new();
        for (node, connection) in self.linked_peers().await {
            if keepers.contains(&node.node_id.as_str()) {
                let (peer, route) = (node.node_id, Route::Direct);
                linked.push(Source {
                    peer,
                    connection,
                    route,
                });
            }
        }
        let direct = get_from(&linked, shard).await;
        let Some(further) = reflectors.checked_sub(1).filter(|_| direct.is_err()) else {
            return direct;
        };
        for keeper in keepers {
            let by_way = self.who_reaches(keeper, None, further).await;
            if let Ok(found) = get_from(&by_way, shard).await {
                return Ok(found);
            }
        }
        Err(anyhow!("none of the nodes that keep it can be reached"))
    }

    /// The peers but `asker` that are linked to `node`, or reach it by way of `further` reflectors.
    pub(super) async fn who_reaches(
        &self,
        node: &str,
        asker: Option<&str>,
        further: u8,
    ) -> Vec<Source> {
        let others = self.linked_peers().await.into_iter();
        let others = others.filter(|(peer, _)| Some(peer.node_id.as_str()) != asker);
        let asked =
            others.map(|(peer, connection)| reaches(peer.node_id, connection, node, further));
        join_all(asked).await.into_iter().flatten().collect()
    }
}

async fn reaches(
    peer: String,
    connection: Arc<stoq::Connection>,
    node: &str,
    further: u8,
) -> Option<Source> {
    let node = node.to_string();
    let wish = Wish::Reaches {
        node: node.clone(),
        further,
    };
    let limit = ANSWER_WITHIN * (u32::from(further) + 1);
    let answer = wish.put_to(&connection, limit).await.ok()?;
    let route = Route::To { node, further };
    bincode::deserialize::<bool>(&answer)
        .is_ok_and(|reaches| reaches)
        .then_some(Source {
            peer,
            connection,
            route,
        })
}

#[cfg(test)]
#[path = "tests/kept_shards.rs"]
mod tests;
