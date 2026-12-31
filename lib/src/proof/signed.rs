// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What a node signs: a proof on the wire, a receipt, an exchange.

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// WireSignedProof — canonical FALCON-signed proof envelope
// ---------------------------------------------------------------------------

/// Wire format for FALCON-signed state proofs.
///
/// Wraps serialized proof bytes with a FALCON-1024 detached signature over
/// `BLAKE3(proof_bytes || nonce)`, the signer's public key, and a
/// replay-prevention nonce. TrustChain generates and verifies these; the shape
/// lives here so STOQ / BlockMatrix can carry it without a TrustChain dep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireSignedProof {
    /// Serialized proof (e.g. JSON `StateProof`).
    #[serde(with = "crate::bytes_in_text")]
    pub proof_bytes: Vec<u8>,
    /// FALCON-1024 detached signature over `BLAKE3(proof_bytes || nonce)`.
    #[serde(with = "crate::bytes_in_text")]
    pub signature: Vec<u8>,
    /// Signer's full FALCON-1024 public key.
    #[serde(with = "crate::bytes_in_text")]
    pub signer_pubkey: Vec<u8>,
    /// Random nonce to prevent replay attacks.
    pub nonce: [u8; 32],
}

impl WireSignedProof {
    /// Raw FALCON-1024 public key that signed this proof.
    pub fn signer_pubkey_bytes(&self) -> &[u8] {
        &self.signer_pubkey
    }

    /// True iff this proof was signed by `pubkey` (raw FALCON bytes).
    pub fn signer_matches(&self, pubkey: &[u8]) -> bool {
        self.signer_pubkey == pubkey
    }
}

/// Commitment (`hm:pos:op:v1`) to an operation and its inputs, made before execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OperationCommitment(pub [u8; 32]);

impl OperationCommitment {
    /// Commit to the BLAKE3 hash of the inputs, then the operation name (sole variable field).
    pub fn new(operation: &str, input_hash: &[u8; 32]) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"hm:pos:op:v1").update(input_hash);
        Self(*h.update(operation.as_bytes()).finalize().as_bytes())
    }
}

/// Receipt after execution: `answered` binds operation and context; `output` hashes the result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExecutionReceipt {
    pub answered: [u8; 32],
    pub output: [u8; 32],
}

impl ExecutionReceipt {
    /// Receipt (`hm:pos:receipt:v1`) for `operation` executed under bilateral `context`.
    pub fn new(operation: &OperationCommitment, context: &[u8; 32], output: [u8; 32]) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(b"hm:pos:receipt:v1").update(&operation.0);
        let answered = *h.update(context).finalize().as_bytes();
        Self { answered, output }
    }
    /// True iff this receipt answers exactly `operation` under `context`.
    pub fn answers(&self, operation: &OperationCommitment, context: &[u8; 32]) -> bool {
        *self == Self::new(operation, context, self.output)
    }
}

/// One exchange: presenter's [`StateProof::hash`], bilateral context, operation and receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExchangeRecord {
    pub presenter_proof: [u8; 32],
    pub context: [u8; 32],
    pub operation: OperationCommitment,
    pub receipt: ExecutionReceipt,
}

impl ExchangeRecord {
    /// Commitment (`hm:pos:exchange:v1`) over every field; fails unless the receipt answers.
    pub fn commitment(&self) -> anyhow::Result<[u8; 32]> {
        let answered = self.receipt.answers(&self.operation, &self.context);
        anyhow::ensure!(answered, "receipt answers another operation or context");
        let mut h = blake3::Hasher::new();
        h.update(b"hm:pos:exchange:v1");
        h.update(&self.presenter_proof).update(&self.context);
        h.update(&self.operation.0).update(&self.receipt.answered);
        h.update(&self.receipt.output);
        Ok(*h.finalize().as_bytes())
    }
}
