// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The state proof a node makes about something of its own, with nobody asking: its root, or a file
//! it signs. It is kept, and holds for as long as the thing does.

use std::time::SystemTime;

use anyhow::{ensure, Result};
use hypermesh_lib::{
    authz::Direction, AssetId, GrantScope, NetworkId, NodeId, NodeSigner, OperationScope,
    ProofVerifyContext, StateProof, StateRequirements, WireSignedProof,
};

use crate::proof_of_state::contextual_verifier::{kept_proof, signed_proof_for};

/// Prove, as the node `us`, that `what` is ours, for `purpose` and no other.
pub(super) async fn prove_own(
    us: &(dyn NodeSigner + Send + Sync),
    purpose: &str,
    what: &[u8],
) -> Result<WireSignedProof> {
    signed_proof_for(us, &about(us.public_key_bytes(), purpose, what)).await
}

/// Whether `node` made `proof` about `what`, for `purpose`.
pub(super) fn check_own(
    proof: &WireSignedProof,
    node: &str,
    purpose: &str,
    what: &[u8],
) -> Result<StateProof> {
    let key = proof.signer_pubkey_bytes();
    ensure!(
        NodeId::from_public_key(key).to_hex() == node,
        "this comes from another node than {node}"
    );
    kept_proof(proof, &about(key, purpose, what))
}

/// What the proof is about. No request can lead a node to make the same one: in a request, the node
/// that is asked is another than the one that proves.
fn about(key: &[u8], purpose: &str, what: &[u8]) -> ProofVerifyContext {
    ProofVerifyContext {
        session_id: NodeId::from_public_key(key).0,
        challenge: blake3::derive_key(purpose, what),
        epoch: 0,
        peer_pubkey: key.to_vec(),
        network_id: NetworkId([0; 16]),
        legacy_scope: None,
        scope: OperationScope::Asset(
            AssetId(blake3::hash(what).to_hex().to_string()),
            GrantScope::Read,
        ),
        work_preimage: purpose.into(),
        requirements: StateRequirements::default(),
        now: SystemTime::now(),
        direction: Direction::InitiatorToResponder,
        bilateral: None,
    }
}
