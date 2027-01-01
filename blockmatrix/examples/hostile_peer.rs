// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! A peer that proves who it is and then sends nonsense, for the gate's scenario `hostile`, or lies,
//! for `load`, or sends more than its share, for `greedy`, or signs odd things, for `odd`, or stops in
//! the middle, for `stalled`.
//!
//! usage: hostile_peer <[ipv6]:port of a node> <network id> <private|public>
//!        [node id | greedy | odd <folder of received chains> <number>
//!         | asks <folder of shards> <links> | sends <folder of shards> <links>]
//!
//! With a node id it says how busy that node is, then that it is busier than possible itself, prints
//! its own node id, and stays until its input ends. With `greedy` it sends whatever a node keeps
//! ([`greedy`]), with `odd` what follows from the number ([`odd`]), and with `asks` or `sends` it is so
//! many peers that ask for shards and do not take them, or send one without an end ([`stalled`]).
//! Without any of them, for every message type, known or not: lengths that are too large, cut-off
//! messages, and text whose characters lie across the places where a node might cut it.

use std::net::Ipv6Addr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use blockmatrix::identity::FalconIdentity;
use blockmatrix::matrix::coordinate::MatrixCoordinate;
use blockmatrix::network::shard_transport::peer_shard_id;
use blockmatrix::network::{NetworkManager, NetworkNode, SignedEncryptionKey, TAG_METRICS};
use blockmatrix::proof_of_state::BlockMatrixProofProvider;
use hypermesh_lib::{NodeSigner, PrivacyMode, StateProofProvider};
use ngauge::streaming::{LoadSnapshot, MetricsFrame, MetricsPayload};
use stoq::transport::NetworkType;
use stoq::{StoqTransport, TransportConfig};
use tokio::io::AsyncReadExt;

#[path = "hostile/greedy.rs"]
mod greedy;
#[path = "hostile/odd.rs"]
mod odd;
#[path = "hostile/stalled.rs"]
mod stalled;

/// `é` takes two bytes: here bytes 7-8 and 15-16.
const TEXT: &str = "0123456é89abcdéfghij0123456é";
const FIELDS: [&str; 14] = [
    "sender",
    "source_node",
    "fingerprint",
    "old_key_fingerprint",
    "new_key_fingerprint",
    "reason",
    "request_id",
    "node_id",
    "asset_id",
    "message_id",
    "transfer_id",
    "network_id",
    "name",
    "payload",
];

fn payloads() -> Vec<Vec<u8>> {
    let mut all: Vec<Vec<u8>> = (0..=80).map(|length| vec![0xff; length]).collect();
    all.extend([1, 4, 8, 32, 40, 44, 80].map(|length| vec![0x00; length]));
    all.extend([4, 8, 40].map(|length| vec![0x7f; length]));
    let mut object: serde_json::Map<_, _> = FIELDS
        .map(|name| (name.to_string(), TEXT.into()))
        .into_iter()
        .collect();
    object.insert("entries".into(), serde_json::json!([]));
    let object = serde_json::Value::from(object);
    all.push(object.to_string().into_bytes());
    all.push(
        serde_json::json!([object, TEXT, 1e308, -1])
            .to_string()
            .into_bytes(),
    );
    all.push("[".repeat(100_000).into_bytes());
    all.push(TEXT.as_bytes().to_vec());
    all
}

/// A report as a node sends it, in the name of `node`.
async fn report(target: &NetworkNode, node: &str, cpu: f64) -> Result<()> {
    let frame = MetricsFrame {
        source_node: peer_shard_id(node),
        timestamp_us: 0,
        privacy_mode: PrivacyMode::PUBLIC,
        payload: MetricsPayload::Load(LoadSnapshot {
            cpu: Some(cpu),
            memory: Some(cpu),
            kept_bytes: 999_000_000_000,
            lendable_bytes: 0,
            uptime_secs: 0,
        }),
        sequence: 0,
    };
    target.send_tagged(TAG_METRICS, &frame.encode()?).await
}

async fn connect(
    node: &str,
    network: &str,
    mode: PrivacyMode,
    identity: Arc<FalconIdentity>,
    from: Ipv6Addr,
) -> Result<NetworkManager> {
    let config = TransportConfig {
        port: 0,
        bind_address: from,
        ..TransportConfig::default()
    };
    let key = SignedEncryptionKey::issue(&identity)?;
    let signer: Arc<dyn NodeSigner> = identity;
    let proofs: Arc<dyn StateProofProvider> = Arc::new(BlockMatrixProofProvider::new(
        signer.node_id().to_string(),
        signer.clone(),
    ));
    let transport = StoqTransport::new_for_network(config, NetworkType::P2P);
    let transport = Arc::new(transport.await?);
    let at = MatrixCoordinate::new(7, 7, 7)?;
    let manager =
        NetworkManager::new(at, transport, mode, vec![], signer, proofs, network.into()).await?;
    let manager = manager.with_encryption_key(key);
    manager.connect_to_peer(node.parse()?, None).await?;
    Ok(manager)
}

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut next = || {
        args.next()
            .context("usage: hostile_peer <node> <network id> <mode>")
    };
    let (node, network, mode) = (next()?, next()?, next()?);
    let mode = if mode == "public" {
        PrivacyMode::PUBLIC
    } else {
        PrivacyMode::PRIVATE
    };
    let about = args.next();
    let (seen, seed) = (args.next(), args.next());
    let identity = Arc::new(FalconIdentity::generate());
    let own_id = identity.node_id().to_string();
    // The addresses it calls from, one after the other. None: whichever the system takes.
    let homes: Vec<Ipv6Addr> = args.map(|home| home.parse()).collect::<Result<_, _>>()?;
    let from = |link: usize| homes.get(link % homes.len().max(1)).copied();
    let from = |link: usize| from(link).unwrap_or(Ipv6Addr::UNSPECIFIED);
    let manager = connect(&node, &network, mode, identity.clone(), from(0)).await?;
    let peers = manager.get_connected_nodes().await;
    let target = peers.first().context("not linked")?;
    if about.as_deref() == Some("greedy") {
        return greedy::run(target, &identity).await;
    }
    if about.as_deref() == Some("odd") {
        let (seen, seed) = seen.zip(seed).context("usage: … odd <folder> <number>")?;
        return odd::run(target, &identity, seen.as_ref(), seed.parse()?).await;
    }
    if let Some(way @ ("asks" | "sends")) = about.as_deref() {
        let (shards, links) = seen.zip(seed).context("usage: … asks <folder> <links>")?;
        let mut peers = vec![manager];
        for link in 1..links.parse::<usize>()? {
            let identity = Arc::new(FalconIdentity::generate());
            peers.push(connect(&node, &network, mode, identity, from(link)).await?);
        }
        return stalled::run(peers, shards.as_ref(), way == "sends").await;
    }
    if let Some(other) = about {
        report(target, &other, 0.999).await?;
        report(target, &own_id, 1e300).await?;
        println!("{own_id}");
        tokio::io::stdin().read_to_end(&mut Vec::new()).await?;
        if let Some(connection) = &target.connection {
            connection.close();
        }
        tokio::time::sleep(Duration::from_millis(200)).await; // for the farewell to leave
        return Ok(());
    }
    let (mut sent, mut refused) = (0, 0);
    for tag in 0..=0x60 {
        for payload in payloads() {
            let sending = target.send_tagged(tag, &payload);
            match tokio::time::timeout(Duration::from_secs(5), sending).await {
                Ok(Ok(())) => sent += 1,
                Ok(Err(_)) => refused += 1,
                Err(_) => anyhow::bail!("the node stopped reading at type 0x{tag:02x}"),
            }
        }
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    println!("sent {sent}, could not send {refused}");
    anyhow::ensure!(refused == 0, "the node hung up");
    Ok(())
}
