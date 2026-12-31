// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Shows a node assets, messages and invites that are signed and in order, but for one odd value in
//! each. Damage on the way ends at the signature; this does not.

use std::path::Path;

use anyhow::{Context, Result};
use blockmatrix::blockchain::block::BlockAssetEntry;
use blockmatrix::blockchain::PresentedAssetChain;
use blockmatrix::identity::FalconIdentity;
use blockmatrix::messaging::message::DirectMessage;
use blockmatrix::network::asset_chain_wire::encode_presented_asset_chain;
use blockmatrix::network::NetworkNode;
use blockmatrix::sharing::invite::ShareInvite;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::{from_value, json, to_value, Value};
use stoq::garble::damage_json;

const INVITE: u8 = 0x05;
const MESSAGE: u8 = 0x06;
/// How many of each are sent.
const CHAINS: usize = 500;
const LETTERS: usize = 60;

/// `seen` is the folder in which another node keeps the chains of its peers: what these are made from.
/// Prints a line for each that the node took.
pub async fn run(
    target: &NetworkNode,
    identity: &FalconIdentity,
    seen: &Path,
    seed: u64,
) -> Result<()> {
    let mut random = StdRng::seed_from_u64(seed);
    let chains = read(seen)?;
    anyhow::ensure!(!chains.is_empty(), "no chains in {}", seen.display());
    let own = identity.node_id.to_string();
    let (mut taken, mut refused) = (0, 0);
    for n in 0..CHAINS {
        // Half of them under the asset's own id, once.
        let salt = (n >= chains.len()).then_some(n);
        let real = &chains[n % chains.len()];
        let (what, chain) = loop {
            // Much of what is odd cannot even be written down as a chain.
            if let Some(odd) = odd(real, identity, salt, &mut random)? {
                break odd;
            }
        };
        let answer = super::greedy::ask(target, &encode_presented_asset_chain(&chain)?).await?;
        if answer.contains("Accepted") {
            println!("taken {} {what}", hex::encode(chain.asset_hash));
            taken += 1;
        } else {
            println!("refused {what}: {answer}");
            refused += 1;
        }
    }
    println!("chains: {taken} taken, {refused} refused");
    for n in 0..LETTERS {
        let (tag, mut letter) = if n % 2 == 0 {
            (MESSAGE, message(&own, &target.node_id))
        } else {
            (INVITE, invite(&own, &target.node_id, n))
        };
        let what = damage_json(&mut letter, &mut random);
        if let Some(signed) = sign(tag, letter, identity)? {
            let answer = super::greedy::ask(target, &signed).await?;
            println!("0x{tag:02x}{what}: {answer}");
        }
    }
    Ok(())
}

fn read(folder: &Path) -> Result<Vec<PresentedAssetChain>> {
    let mut chains = Vec::new();
    for file in std::fs::read_dir(folder)? {
        chains.push(serde_json::from_slice(&std::fs::read(file?.path())?)?);
    }
    Ok(chains)
}

/// `real` as if it were the signer's, with one value that is odd. `None` if that cannot even be said.
fn odd(
    real: &PresentedAssetChain,
    identity: &FalconIdentity,
    salt: Option<usize>,
    random: &mut StdRng,
) -> Result<Option<(String, PresentedAssetChain)>> {
    let signed = real.entries.first().and_then(|e| e.signed_proof.as_ref());
    let signer = &signed.context("a chain without signature")?.signer_pubkey;
    let signer = hypermesh_lib::NodeId::from_public_key(signer).to_hex();
    let mut asset = real.asset_hash;
    if let Some(salt) = salt {
        asset = *blake3::hash(&[&asset[..], &salt.to_le_bytes()].concat()).as_bytes();
    }
    let owned = |value: Value| -> Result<Value> {
        let text = value.to_string();
        let text = text.replace(signer.as_str(), &identity.node_id.to_string());
        Ok(serde_json::from_str(&text)?)
    };
    let at = random.gen_range(0..real.entries.len());
    let (mut what, mut entries) = (String::new(), Vec::<BlockAssetEntry>::new());
    for (seq, entry) in real.entries.iter().enumerate() {
        let mut parts = owned(json!({
            "proof": entry.state_proof,
            "pointer": entry.storage_pointer,
            "of": entry.registration,
        }))?;
        if parts["of"]["content_hash"] == json!(real.asset_hash) {
            parts["of"]["content_hash"] = json!(asset);
        }
        if seq == at {
            what = damage_json(&mut parts, random);
        }
        let mut part = |name| parts.get_mut(name).map(Value::take).unwrap_or_default();
        let (Ok(proof), Ok(pointer), Ok(of)) = (
            from_value(part("proof")),
            from_value(part("pointer")),
            from_value(part("of")),
        ) else {
            return Ok(None);
        };
        let mut entry = BlockAssetEntry::new_bound(asset, &proof, pointer, of);
        entry.set_asset_lineage(entries.last().map(BlockAssetEntry::lineage_id), seq as u64);
        entry.sign_proof(identity).map_err(anyhow::Error::msg)?;
        entries.push(entry);
    }
    Ok(Some((what, PresentedAssetChain::new(asset, entries))))
}

fn message(from: &str, to: &str) -> Value {
    let text = "text/plain".to_string();
    let mut message = DirectMessage::new(from.into(), Some("Zoë".into()), to.into(), text, None);
    message.encrypted_body = vec![7; 60];
    message.kem_ciphertext = vec![7; 1568];
    to_value(message).unwrap_or_default()
}

fn invite(from: &str, to: &str, n: usize) -> Value {
    let map = json!({"data_shards": 4, "parity_shards": 2, "original_size": 1000, "shards": []});
    let (from, to, name) = (from.to_string(), to.to_string(), "holiday.jpg".to_string());
    let asset = blake3::hash(&n.to_le_bytes()).to_string();
    let map = map.to_string().into_bytes();
    let now = chrono::Utc::now().timestamp();
    let id = format!("invite-{n}");
    let invite = ShareInvite::new(
        id,
        asset,
        from,
        Some("Zoë".into()),
        to,
        name,
        1000,
        6,
        map,
        now,
    );
    to_value(invite).unwrap_or_default()
}

/// The letter as it is sent, signed as it is now.
fn sign(tag: u8, letter: Value, identity: &FalconIdentity) -> Result<Option<Vec<u8>>> {
    let signed = if tag == MESSAGE {
        let Ok(mut message) = from_value::<DirectMessage>(letter) else {
            return Ok(None);
        };
        message.sign(identity)?;
        serde_json::to_vec(&message)?
    } else {
        let Ok(mut invite) = from_value::<ShareInvite>(letter) else {
            return Ok(None);
        };
        invite.sign(identity)?;
        serde_json::to_vec(&invite)?
    };
    Ok(Some([&[tag][..], &signed].concat()))
}
