// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What a peer shows to say who it is.

use hypermesh_lib::proof::StateProof;
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime};

/// Proof of State token carried on the STOQ wire.
///
/// CANONICAL MODEL: the four proofs are **not** redefined here. The single
/// source of truth for `StakeProof` / `WorkProof` / `SpaceProof` / `TimeProof`
/// and their composite `StateProof` is `hypermesh_lib::proof`. This token wraps
/// that canonical proof with the transport-level bindings STOQ needs
/// (matrix position, chain continuity, signature, expiry).
///
/// - **PoStake = WHO / authorization.** `issuer_pubkey` is the FALCON-1024
///   identity binding; `proof.stake_proof.stake_holder_id` is its BLAKE3 hex.
///   There is no stake amount anywhere in this type.
/// - **PoWork = the hash of the work done** (`proof.work_proof.work_hash`).
///   There is no difficulty target and no leading-zero requirement.
/// - **PoSpace = WHERE.** Capacity is a descriptive attribute, never a gate.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PosToken {
    /// Token identifier
    pub id: Vec<u8>,

    /// The canonical four-proof set (WHO / WHAT / WHERE / WHEN).
    pub proof: StateProof,

    /// Matrix position (x, y, z) this token is bound to in the Block-MATRIX
    /// topology — the transport-level expression of WHERE.
    pub matrix_position: (u32, u32, u32),

    /// Sequence number for wire ordering (transport-level WHEN).
    pub sequence: u64,

    /// Previous token hash for chain continuity (transport-level WHEN).
    pub prev_hash: Vec<u8>,

    /// FALCON-1024 public key of the authorized identity (PoStake = WHO).
    pub issuer_pubkey: Vec<u8>,

    /// Token signature (from issuer)
    pub signature: Vec<u8>,

    /// Token expiry time — how long the authorization is valid.
    pub expires_at: SystemTime,
}

impl PosToken {
    /// BLAKE3 hex of the issuer public key — the identity that
    /// `proof.stake_proof.stake_holder_id` must be bound to.
    pub fn issuer_identity(&self) -> String {
        hypermesh_lib::NodeId::from_public_key(&self.issuer_pubkey).to_hex()
    }

    /// True iff the authorization identity (WHO) is bound to the issuer key.
    pub fn identity_is_bound(&self) -> bool {
        !self.issuer_pubkey.is_empty()
            && self.proof.stake_proof.stake_holder_id == self.issuer_identity()
    }

    /// Build a token whose PoStake authorization is bound to `issuer_pubkey`.
    ///
    /// Overwrites `proof.stake_proof.stake_holder_id` with the BLAKE3 hex of the
    /// issuer key so that WHO is always the identity that signs the token. The
    /// `signature` field is left empty for the caller to fill in.
    pub fn for_identity(
        id: Vec<u8>,
        issuer_pubkey: Vec<u8>,
        mut proof: StateProof,
        matrix_position: (u32, u32, u32),
        sequence: u64,
        prev_hash: Vec<u8>,
        valid_for: Duration,
    ) -> Self {
        proof.stake_proof.stake_holder_id =
            hypermesh_lib::NodeId::from_public_key(&issuer_pubkey).to_hex();

        Self {
            id,
            proof,
            matrix_position,
            sequence,
            prev_hash,
            issuer_pubkey,
            signature: Vec::new(),
            expires_at: SystemTime::now() + valid_for,
        }
    }
}
