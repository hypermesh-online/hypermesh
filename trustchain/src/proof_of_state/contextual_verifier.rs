// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! State proofs made for one request, and their judge.
//!
//! The proof of work of such a proof is the hash of the request itself: who asks whom for what on
//! which asset, and the challenge the judge gave out for it. A copied proof fits no other request,
//! and the same one passes only once.

use std::time::Duration;

use anyhow::{bail, ensure, Context, Result};
use async_trait::async_trait;
use hypermesh_lib::{
    AssetId, ContextualProofVerifier, GrantScope, NodeId, NodeSigner, ProofVerifyContext,
    TokenUseContext, VerifiedStateToken, VerifierKey, MAX_ENVELOPE_BYTES,
};

use super::validator::FourProofValidator;
use super::{
    wire, ReplayTable, ScopedAuthority, StateProof, StateProofOps, StateProofResult,
    WireSignedProof,
};

const MAX_AGE: Duration = Duration::from_secs(60);
/// How far apart the clocks of two nodes may be.
const MAX_SKEW: Duration = Duration::from_secs(15);
const MAX_REMEMBERED: usize = 16_384;
const MAX_REMEMBERED_PER_NODE: usize = 256;

/// Make the proof that `ctx` asks for, signed by this node.
pub async fn prove(
    signer: &(dyn NodeSigner + Send + Sync),
    ctx: &ProofVerifyContext,
) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&signed_proof_for(signer, ctx).await?)?)
}

pub(crate) async fn signed_proof_for(
    signer: &(dyn NodeSigner + Send + Sync),
    ctx: &ProofVerifyContext,
) -> Result<WireSignedProof> {
    let mut proof = StateProof::generate_from_network(signer.node_id()).await?;
    proof.work_proof.work_hash = ctx.expected_work_hash();
    wire::seal(serde_json::to_vec(&proof)?, signer)
}

#[cfg(test)]
pub(crate) use wire::seal as sealed;

/// The proof in `wire`, if it was made for `ctx`, whenever that was. For what a node says about
/// itself and others keep; a request needs a [`ProofGate`].
pub(crate) fn kept_proof(wire: &WireSignedProof, ctx: &ProofVerifyContext) -> Result<StateProof> {
    let proof = opened(wire, &ctx.peer_pubkey)?;
    names_node(&proof, &NodeId::from_public_key(&ctx.peer_pubkey).to_hex())?;
    ensure!(proof.validate(), "a part of the proof is missing");
    ensure!(
        proof.work_proof.work_hash == ctx.expected_work_hash(),
        "the proof was made for something else"
    );
    Ok(proof)
}

/// What outlives a request: the proofs already used, and the key of the tokens.
pub struct ProofGate {
    used: ReplayTable,
    key: VerifierKey,
}

impl ProofGate {
    pub fn new() -> Result<Self> {
        Ok(Self {
            used: ReplayTable::from_proof_window(
                MAX_REMEMBERED,
                MAX_REMEMBERED_PER_NODE,
                MAX_AGE,
                MAX_SKEW,
            ),
            key: VerifierKey::generate()?,
        })
    }

    /// A judge that asks `authority` who may do what.
    pub fn judge<'a>(&'a self, authority: &'a dyn ScopedAuthority) -> ContextualVerifier<'a> {
        ContextualVerifier {
            gate: self,
            authority,
        }
    }
}

pub struct ContextualVerifier<'a> {
    gate: &'a ProofGate,
    authority: &'a dyn ScopedAuthority,
}

#[async_trait]
impl ContextualProofVerifier for ContextualVerifier<'_> {
    async fn verify(&self, wire: &[u8], ctx: &ProofVerifyContext) -> Result<VerifiedStateToken> {
        let peer = NodeId::from_public_key(&ctx.peer_pubkey).to_hex();
        let proof = signed_proof(wire, &ctx.peer_pubkey)?;
        four_proofs(&proof, &peer).await?;
        let made = proof.time_proof.time_verification_timestamp;
        ensure!(
            self.gate.used.is_fresh(made, ctx.now),
            "the proof is too old, or the clocks of the two nodes disagree"
        );
        ensure!(
            proof.work_proof.work_hash == ctx.expected_work_hash(),
            "the proof was made for another request"
        );
        self.authority.authorize(ctx, &peer)?;
        let (network, session) = (ctx.network_id, &ctx.session_id);
        let used = &self.gate.used;
        used.claim(network, &peer, session, ctx.epoch, &ctx.challenge, ctx.now)?;
        Ok(self.gate.key.mint(peer, ctx))
    }

    fn authorize_asset(
        &self,
        token: VerifiedStateToken,
        use_ctx: &TokenUseContext,
        id: &AssetId,
        act: GrantScope,
    ) -> Result<String> {
        self.gate.key.authorize_asset(token, use_ctx, id, act)
    }

    fn authorize_channel(
        &self,
        token: VerifiedStateToken,
        use_ctx: &TokenUseContext,
    ) -> Result<String> {
        self.gate.key.authorize_channel(token, use_ctx)
    }
}

/// The proof in `wire`, if the node with `public_key` signed it.
fn signed_proof(wire: &[u8], public_key: &[u8]) -> Result<StateProof> {
    ensure!(wire.len() <= MAX_ENVELOPE_BYTES, "the proof is too large");
    let wire = serde_json::from_slice(wire).context("the proof is not a signed one")?;
    opened(&wire, public_key)
}

fn opened(wire: &WireSignedProof, public_key: &[u8]) -> Result<StateProof> {
    ensure!(
        wire.signer_matches(public_key),
        "the proof is signed by another node"
    );
    wire::check_seal(wire)?;
    serde_json::from_slice(&wire.proof_bytes).context("the proof is unreadable")
}

fn names_node(proof: &StateProof, node: &str) -> Result<()> {
    let named = [
        ("space", &proof.space_proof.node_id),
        ("stake", &proof.stake_proof.stake_holder_id),
        ("work", &proof.work_proof.owner_id),
    ];
    if let Some((which, _)) = named.iter().find(|(_, id)| id.as_str() != node) {
        bail!("the proof of {which} is another node's");
    }
    Ok(())
}

/// What to do about it, if the clock of the node that made this proof just now is another than ours.
fn clocks_apart(proof: &StateProof) -> String {
    let made = proof.time_proof.time_verification_timestamp;
    let apart = made.elapsed().unwrap_or_else(|ahead| ahead.duration());
    if apart <= MAX_SKEW {
        return String::new();
    }
    let seconds = apart.as_secs();
    format!(". The clocks of the two nodes are {seconds} seconds apart: set the one that is wrong")
}

/// All four must hold, and be about the node that signed them.
async fn four_proofs(proof: &StateProof, node: &str) -> Result<()> {
    names_node(proof, node)?;
    // A new judge each time: this one remembers failures by the node's name.
    let mut judge = FourProofValidator::production();
    match judge.validate_state_proof(proof).await? {
        StateProofResult::Valid { .. } => Ok(()),
        StateProofResult::Invalid { failed_proofs, .. } => {
            let failed = failed_proofs.join(", ");
            bail!("these proofs do not hold: {failed}{}", clocks_apart(proof))
        }
        StateProofResult::Pending { .. } => bail!("the proofs were not judged"),
    }
}
