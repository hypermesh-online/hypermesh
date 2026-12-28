// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! A peer that proves who it is and then sends nonsense, for the gate's scenario `hostile`.
//!
//! usage: hostile_peer <[ipv6]:port of a node> <network id> <private|public>
//!
//! For every message type, known or not: lengths that are too large, cut-off messages, and text whose
//! characters lie across the places where a node might cut it.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use blockmatrix::identity::FalconIdentity;
use blockmatrix::matrix::coordinate::MatrixCoordinate;
use blockmatrix::network::{NetworkManager, SignedEncryptionKey};
use blockmatrix::proof_of_state::BlockMatrixProofProvider;
use hypermesh_lib::{NodeSigner, PrivacyMode, StateProofProvider};
use stoq::{StoqTransport, TransportConfig};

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

async fn connect(node: &str, network: &str, mode: PrivacyMode) -> Result<NetworkManager> {
    let config = TransportConfig {
        port: 0,
        ..TransportConfig::default()
    };
    let identity = FalconIdentity::generate();
    let key = SignedEncryptionKey::issue(&identity)?;
    let signer: Arc<dyn NodeSigner> = Arc::new(identity);
    let proofs: Arc<dyn StateProofProvider> = Arc::new(BlockMatrixProofProvider::new(
        signer.node_id().to_string(),
        signer.clone(),
    ));
    let transport = Arc::new(StoqTransport::new(config).await?);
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
    let manager = connect(&node, &network, mode).await?;
    let peers = manager.get_connected_nodes().await;
    let target = peers.first().context("not linked")?;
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
