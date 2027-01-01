// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Signing a serialized state proof for the wire, and checking that signature.

use super::WireSignedProof;
use anyhow::{anyhow, Result};
use hypermesh_lib::{sign, NodeSigner};

fn digest(proof_bytes: &[u8], nonce: &[u8; 32]) -> blake3::Hash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(proof_bytes).update(nonce).finalize()
}

/// Sign `proof_bytes` with the node's key.
pub(crate) fn seal(
    proof_bytes: Vec<u8>,
    signer: &(dyn NodeSigner + Send + Sync),
) -> Result<WireSignedProof> {
    let mut nonce = [0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut nonce);
    let signature = signer
        .sign(digest(&proof_bytes, &nonce).as_bytes())
        .map_err(|e| anyhow!("signing failed: {e}"))?;
    Ok(WireSignedProof {
        proof_bytes,
        signature,
        signer_pubkey: signer.public_key_bytes().to_vec(),
        nonce,
    })
}

/// Whether the proof is signed by the key it names. Who holds that key is for the caller to ask.
pub(super) fn check_seal(wire: &WireSignedProof) -> Result<()> {
    let digest = digest(&wire.proof_bytes, &wire.nonce);
    sign::check(&wire.signer_pubkey, digest.as_bytes(), &wire.signature)
        .map_err(|e| anyhow!("the state proof: {e}"))
}
