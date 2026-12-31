// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Sends a node all that it would keep for a peer, and more of it than anybody needs.

use anyhow::{Context, Result};
use blockmatrix::assets::core::AssetRegistration;
use blockmatrix::blockchain::block::{BlockAssetEntry, StoragePointer};
use blockmatrix::blockchain::PresentedAssetChain;
use blockmatrix::identity::FalconIdentity;
use blockmatrix::matrix::coordinate::MatrixCoordinate;
use blockmatrix::messaging::message::DirectMessage;
use blockmatrix::network::asset_chain_wire::encode_presented_asset_chain;
use blockmatrix::network::NetworkNode;
use blockmatrix::network::TAG_GOSSIP;
use serde_json::json;
use trustchain::proof_of_state::{StateProof, StateProofOps};

const SYNC: u8 = 0x10;
const ANNOUNCE: u8 = 0x04;
const MESSAGE: u8 = 0x06;

pub async fn run(target: &NetworkNode, identity: &FalconIdentity) -> Result<()> {
    // Networks that do not exist, with long names.
    for n in 0..100 {
        let network = format!("{n}{}", "x".repeat(900_000));
        let beat = json!({"ReflectorHeartbeat": {
            "network_id": network, "block_height": 1, "health_score": 1.0}});
        target
            .send_tagged(SYNC, &serde_json::to_vec(&beat)?)
            .await?;
    }
    // Nodes that do not exist, and will not have aged by the end of time.
    for round in 0..30 {
        let made_up = |n| {
            json!({"node_id": format!("{round}-{n}"), "version": 1, "stoq_port": 1,
                "coordinate": {"x": 1, "y": 1, "z": 1}, "available_assets": ["a", "b"],
                "privacy_mode": "public", "updated_at": u64::MAX})
        };
        let entries: Vec<_> = (0..5_000).map(made_up).collect();
        let gossip = json!({"sender": "nobody", "entries": entries});
        let gossip = serde_json::to_vec(&gossip)?;
        target.send_tagged(TAG_GOSSIP, &gossip).await?;
    }
    // Shards that do not exist.
    for round in 0..40_u32 {
        let count = 32_000_u32;
        let mut announced = count.to_le_bytes().to_vec();
        for n in 0..count {
            announced
                .extend(blake3::hash(&[round.to_le_bytes(), n.to_le_bytes()].concat()).as_bytes());
        }
        target.send_tagged(ANNOUNCE, &announced).await?;
    }
    messages(target, identity).await?;
    chains(target, identity).await
}

/// Send `payload` and return what the node says to it.
pub async fn ask(target: &NetworkNode, payload: &[u8]) -> Result<String> {
    let connection = target.connection.as_ref().context("not linked")?;
    let mut stream = connection.open_stream().await?;
    if let Err(e) = stream.send(payload).await {
        return Ok(e.to_string()); // The node did not hear it out.
    }
    let answer = stream.receive().await;
    Ok(answer.map_or_else(|e| e.to_string(), |a| String::from_utf8_lossy(&a).into()))
}

async fn messages(target: &NetworkNode, identity: &FalconIdentity) -> Result<()> {
    let message = |length: usize| -> Result<Vec<u8>> {
        let (from, to) = (identity.node_id.to_string(), target.node_id.clone());
        let mut message = DirectMessage::new(from, None, to, "text/plain".into(), None);
        message.encrypted_body = vec![200; length];
        message.sign(identity)?;
        Ok([&[MESSAGE][..], &serde_json::to_vec(&message)?].concat())
    };
    println!(
        "message of 3 MB: {}",
        ask(target, &message(3_000_000)?).await?
    );
    for n in 1..=200 {
        let answer = ask(target, &message(60_000)?).await?;
        if !answer.contains("Accepted") {
            println!("message {n}: {answer}");
            return Ok(());
        }
    }
    println!("message 200: Accepted");
    Ok(())
}

async fn chains(target: &NetworkNode, identity: &FalconIdentity) -> Result<()> {
    let node = identity.node_id.to_string();
    let proof = StateProof::generate_from_network(&node).await?;
    let registration = AssetRegistration::genesis(MatrixCoordinate::new(7, 7, 7)?);
    for n in 1..=8_u8 {
        let asset = [n; 32];
        let mut entries: Vec<BlockAssetEntry> = Vec::new();
        for seq in 0..400 {
            let pointer = StoragePointer::Genesis;
            let mut entry =
                BlockAssetEntry::new_bound(asset, &proof, pointer, registration.clone());
            entry.set_asset_lineage(entries.last().map(BlockAssetEntry::lineage_id), seq);
            entry.sign_proof(identity).map_err(anyhow::Error::msg)?;
            entries.push(entry);
        }
        let chain = encode_presented_asset_chain(&PresentedAssetChain::new(asset, entries))?;
        let answer = ask(target, &chain).await?;
        if !answer.contains("Accepted") {
            println!("chain {n}: {answer}");
            return Ok(());
        }
    }
    println!("chain 8: Accepted");
    Ok(())
}
