// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Peers that stay linked and stop in the middle: they ask for shards and take none, or begin to
//! send one and never end it. Lines and machines that hang look like this from the other side.

use std::path::Path;
use std::time::Duration;

use anyhow::{ensure, Context, Result};
use blockmatrix::network::{NetworkManager, MAX_PEER_MESSAGE_BYTES};
use tokio::io::AsyncReadExt;
use tokio::task::JoinSet;

const SHARD_SEND: u8 = 0x01;
const SHARD_FETCH: u8 = 0x02;
const PIECE: usize = 16 * 1024;
/// Questions of each peer that wait at the same time.
const AT_ONCE: usize = 8;

/// Every one of `peers` stops with what is in `shards`, the folder of the node they are linked to.
/// Says so, and stays until its input ends.
pub async fn run(peers: Vec<NetworkManager>, shards: &Path, sends: bool) -> Result<()> {
    let names = std::fs::read_dir(shards)?.map(|entry| Ok(entry?.file_name()));
    let names: Vec<_> = names.collect::<std::io::Result<_>>()?;
    let ids = names
        .iter()
        .filter_map(|name| hex::decode(name.to_str()?).ok());
    let ids: Vec<_> = ids.filter(|id| id.len() == 32).collect();
    ensure!(!ids.is_empty(), "no shards in that folder");
    let mut stalled = JoinSet::new();
    for (number, peer) in peers.iter().enumerate() {
        let linked = peer.get_connected_nodes().await;
        let connection = linked.first().and_then(|node| node.connection.clone());
        let connection = connection.context("not linked")?;
        for question in 0..AT_ONCE {
            let connection = connection.clone();
            let id = ids[(number + question) % ids.len()].clone();
            stalled.spawn(async move {
                let mut stream = connection.open_stream().await?;
                if sends {
                    stream.write_discriminator(SHARD_SEND).await?;
                    // In small pieces: this side is to need little memory for it.
                    for _ in 0..MAX_PEER_MESSAGE_BYTES / PIECE - 1 {
                        stream.write_msg(&[0; PIECE - 4]).await?;
                    }
                } else {
                    stream.send(&[&[SHARD_FETCH][..], &id].concat()).await?;
                }
                std::future::pending::<()>().await;
                drop(stream);
                anyhow::Ok(())
            });
        }
    }
    println!("{} peers wait", peers.len());
    tokio::io::stdin().read_to_end(&mut Vec::new()).await?;
    for peer in &peers {
        for node in peer.get_connected_nodes().await {
            node.connection.iter().for_each(|link| link.close());
        }
    }
    tokio::time::sleep(Duration::from_millis(200)).await; // for the farewells to leave
    Ok(())
}
