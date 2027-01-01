// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! One entry of a block: an asset, its proof and where its bytes are.

use blake3::Hasher;
use serde::{Deserialize, Serialize};
use trustchain::proof_of_state::{StateProof, WireSignedProof};

use crate::assets::core::AssetRegistration;
use crate::matrix::coordinate::MatrixCoordinate;

/// Where the actual asset data lives (the block only stores a pointer).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum StoragePointer {
    /// Asset data stored locally at this path
    Local { path: String },
    /// Asset data sharded across matrix positions
    Sharded {
        /// BLAKE3 hash of each shard
        shard_hashes: Vec<[u8; 32]>,
        /// Matrix positions where shards are placed
        placements: Vec<MatrixCoordinate>,
    },
    /// Genesis assets — no external storage, the registration IS the data
    Genesis,
}

/// Bind a state proof to a specific asset hash and compute its proof hash.
///
/// This is the **signed-to-content** half of the mirror invariant (P1). The
/// asset's content hash is written into `SpaceProof.file_hash` (as lowercase
/// hex) so the proof can no longer be detached from its content and replayed
/// against a *different* asset. Because `proof_hash = BLAKE3(serialize(proof))`
/// covers `file_hash`, and the block hash commits to `(asset_hash, proof_hash)`,
/// moving a proof to another asset would require a BLAKE3 collision.
///
/// Returns `(bound_proof, proof_hash)`. The caller stores both in the entry.
///
/// Note: this does NOT change `Block::calculate_hash` — it only changes the
/// *value* of `file_hash` (and therefore `proof_hash`) at construction time,
/// exactly as the device-auth proof-derivation change did. A fixed `Block`
/// value re-hashes byte-identically.
pub fn bind_proof_to_asset(
    asset_hash: &[u8; 32],
    state_proof: &StateProof,
) -> (StateProof, [u8; 32]) {
    let mut bound = state_proof.clone();
    bound.space_proof.file_hash = hex::encode(asset_hash);
    let proof_bytes = bound.to_bytes().unwrap_or_default();
    let proof_hash = *blake3::hash(&proof_bytes).as_bytes();
    (bound, proof_hash)
}

/// A single asset entry within a block.
///
/// Each entry is self-contained: content hash, proof, and storage pointer.
/// Assets within a block can reference each other by content hash (hA).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct BlockAssetEntry {
    /// hA = BLAKE3(Brotli(Asset)) — content address of the compressed asset
    pub asset_hash: [u8; 32],

    /// hπ = BLAKE3(StateProof) — integrity hash of the proof
    pub proof_hash: [u8; 32],

    /// The full state proof (PoStake/PoTime/PoSpace/PoWork)
    pub state_proof: StateProof,

    /// FALCON-1024 signed envelope over the (JSON-serialized) `state_proof`.
    ///
    /// H3 (block-accept PoS hardening): the bare `state_proof` above carries no
    /// signature, so block-accept could only validate it STRUCTURALLY. This
    /// envelope binds the proof to the producing node's FALCON-1024 identity key
    /// (`WireSignedProof.signer_pubkey`) with a detached signature over
    /// `BLAKE3(proof_bytes || nonce)` — the SAME recipe the STOQ handshake uses
    /// (`TrustChainProofProvider::generate_proof`). `insert_received_block`
    /// FALCON-verifies it and binds `BLAKE3(signer_pubkey)` to the entry's
    /// claimed author before running structural validation.
    ///
    /// `Option<..>` + `#[serde(default)]`: on the JSON wire path old blocks
    /// (produced before H3) deserialize as `None`; the compat flag on the
    /// accept path decides whether a `None`/legacy entry is tolerated during a
    /// one-release migration. Populated at the single local-write chokepoint
    /// (`NodeBlockchain::add_block`) when the chain has a signer; produced
    /// blocks then carry it to peers over the wire.
    ///
    /// NOTE (bincode on-disk): `#[serde(default)]` only rescues self-describing
    /// formats (JSON). The persisted on-disk format is bincode (non
    /// self-describing, positional) — so old V1 payloads written before this
    /// field existed cannot be read after this schema change regardless of
    /// `#[serde(default)]`. That is the documented wipe-on-block-format-change
    /// situation (CLAUDE.md); we do NOT destructively migrate persisted data
    /// here, and this field is EXCLUDED from `calculate_hash` so it never
    /// changes an existing block's canonical hash.
    #[serde(default)]
    pub signed_proof: Option<WireSignedProof>,

    /// Where the actual data lives
    pub storage_pointer: StoragePointer,

    /// Asset registration metadata (category, network scope, etc.)
    pub registration: AssetRegistration,
}

impl BlockAssetEntry {
    /// Construct an entry with its proof cryptographically bound to `asset_hash`.
    ///
    /// This is the sanctioned way to build an entry: it guarantees the
    /// signed-to-content half of the mirror invariant holds by construction —
    /// `state_proof.space_proof.file_hash == hex(asset_hash)` and
    /// `proof_hash == BLAKE3(serialize(bound_proof))`.
    pub fn new_bound(
        asset_hash: [u8; 32],
        state_proof: &StateProof,
        storage_pointer: StoragePointer,
        registration: AssetRegistration,
    ) -> Self {
        let (bound_proof, proof_hash) = bind_proof_to_asset(&asset_hash, state_proof);
        Self {
            asset_hash,
            proof_hash,
            state_proof: bound_proof,
            signed_proof: None,
            storage_pointer,
            registration,
        }
    }

    /// Verify the **signed-to-content** binding: the proof references THIS
    /// entry's `asset_hash` via `SpaceProof.file_hash`.
    ///
    /// A mirror whose proof is not bound to its content is rejected — a valid
    /// proof for asset A cannot be replayed inside an entry claiming asset B.
    pub fn content_binding_ok(&self) -> bool {
        self.state_proof.space_proof.file_hash == hex::encode(self.asset_hash)
    }

    /// S3.2 — stamp this entry's ASSET LINEAGE into the proof body and
    /// re-derive `proof_hash`.
    ///
    /// The lineage pointer lives inside `state_proof` (see
    /// [`StateProof::prev_asset_entry`]), so writing it necessarily changes
    /// `proof_hash = BLAKE3(serialize(state_proof))`. This re-runs
    /// [`bind_proof_to_asset`] so the signed-to-content binding
    /// (`space_proof.file_hash == hex(asset_hash)`) is preserved and the entry
    /// stays internally consistent by construction.
    ///
    /// Any previously attached `signed_proof` is DROPPED: an H3 envelope signs
    /// the proof bytes, and those bytes just changed — keeping the old envelope
    /// would leave an entry whose signature no longer wraps its proof. The
    /// write chokepoint stamps lineage BEFORE signing, so nothing is lost.
    ///
    /// This is a method change only: no `BlockAssetEntry` field is added, and
    /// `Block::calculate_hash` still commits to exactly
    /// `(asset_hash || proof_hash)` — the lineage reaches the block hash
    /// TRANSITIVELY, through `proof_hash`.
    pub fn set_asset_lineage(&mut self, prev_asset_entry: Option<String>, asset_seq: u64) {
        self.state_proof.prev_asset_entry = prev_asset_entry;
        self.state_proof.asset_seq = asset_seq;
        let (bound, proof_hash) = bind_proof_to_asset(&self.asset_hash, &self.state_proof);
        self.state_proof = bound;
        self.proof_hash = proof_hash;
        self.signed_proof = None;
    }

    /// S3.2 — this entry's lineage identity: what a SUCCESSOR entry for the
    /// same asset must carry in `prev_asset_entry`.
    ///
    /// Lowercase hex of `proof_hash`, which is the value
    /// `Block::calculate_hash` already commits to for this entry.
    pub fn lineage_id(&self) -> String {
        hex::encode(self.proof_hash)
    }

    /// S3.2 — the predecessor this entry claims for its asset, if any.
    pub fn prev_asset_entry(&self) -> Option<&str> {
        self.state_proof.prev_asset_entry.as_deref()
    }

    /// S3.2 — this entry's position in its asset's chain (0 = asset genesis).
    pub fn asset_seq(&self) -> u64 {
        self.state_proof.asset_seq
    }

    /// Whether `shard` is one of the asset's.
    pub fn lists_shard(&self, shard: &[u8; 32]) -> bool {
        match &self.storage_pointer {
            StoragePointer::Sharded { shard_hashes, .. } => shard_hashes.contains(shard),
            _ => false,
        }
    }

    /// S3.2 — does this entry claim to be its asset's FIRST entry?
    pub fn is_asset_genesis(&self) -> bool {
        self.state_proof.is_asset_genesis()
    }

    /// S3.2 — is this entry a well-formed successor of `predecessor`?
    ///
    /// Both halves are checked: the prev-pointer must name the predecessor's
    /// `lineage_id`, and the sequence must advance by exactly one.
    ///
    /// The successor sequence is computed with `checked_add`: at `u64::MAX` the
    /// answer is "no successor exists", not a wrap to 0 — an asset chain cannot
    /// be re-rooted by overflowing its counter.
    pub fn succeeds(&self, predecessor: &BlockAssetEntry) -> bool {
        let Some(expected_seq) = predecessor.asset_seq().checked_add(1) else {
            return false;
        };
        self.asset_hash == predecessor.asset_hash
            && self.prev_asset_entry() == Some(predecessor.lineage_id().as_str())
            && self.asset_seq() == expected_seq
    }

    /// Attach a FALCON-1024 signed envelope over this entry's `state_proof`.
    ///
    /// Cryptographic commitment over the entry's metadata and proofs:
    /// (asset_hash || proof_hash || bincode(storage_pointer) || bincode(registration))
    pub fn entry_commitment(&self) -> [u8; 32] {
        let mut hasher = Hasher::new();
        hasher.update(&self.asset_hash);
        hasher.update(&self.proof_hash);
        if let Ok(storage_bytes) = bincode::serialize(&self.storage_pointer) {
            hasher.update(&storage_bytes);
        }
        if let Ok(reg_bytes) = bincode::serialize(&self.registration) {
            hasher.update(&reg_bytes);
        }
        *hasher.finalize().as_bytes()
    }

    /// H3: this is the single local-write signing step. It serializes the
    /// **bound** `state_proof` (whose `space_proof.file_hash` already equals
    /// `hex(asset_hash)`), binds storage pointer and registration metadata,
    /// signs `BLAKE3(proof_bytes || storage_bytes || reg_bytes || nonce)` with the node's FALCON key,
    /// and stores the resulting [`WireSignedProof`] in `signed_proof`.
    pub fn sign_proof(
        &mut self,
        signer: &(dyn hypermesh_lib::NodeSigner + Send + Sync),
    ) -> Result<(), String> {
        let proof_bytes = self
            .state_proof
            .to_bytes()
            .map_err(|e| format!("failed to serialize state_proof for signing: {e}"))?;

        let storage_bytes = bincode::serialize(&self.storage_pointer)
            .map_err(|e| format!("failed to serialize storage_pointer for signing: {e}"))?;
        let reg_bytes = bincode::serialize(&self.registration)
            .map_err(|e| format!("failed to serialize registration for signing: {e}"))?;

        let mut nonce = [0u8; 32];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut nonce);

        let mut hasher = Hasher::new();
        hasher.update(&proof_bytes);
        hasher.update(&storage_bytes);
        hasher.update(&reg_bytes);
        hasher.update(&nonce);
        let digest = hasher.finalize();

        let signature = signer
            .sign(digest.as_bytes())
            .map_err(|e| format!("FALCON signing failed: {e}"))?;

        self.signed_proof = Some(WireSignedProof {
            proof_bytes,
            signature,
            signer_pubkey: signer.public_key_bytes().to_vec(),
            nonce,
        });
        Ok(())
    }

    /// FALCON-verify the attached `signed_proof` and confirm it wraps THIS
    /// entry's `state_proof`, `storage_pointer`, and `registration`.
    ///
    /// H3 accept-path verify. Returns `Ok(signer_pubkey)` when:
    /// 1. `signed_proof` is present,
    /// 2. its `proof_bytes` equal the canonical binary serialization of `self.state_proof`
    ///    (the envelope signs the proof we actually carry — no bait-and-switch),
    /// 3. the FALCON-1024 detached signature over `BLAKE3(proof_bytes || storage_bytes || reg_bytes || nonce)`
    ///    verifies against the embedded `signer_pubkey`.
    ///
    /// The caller then binds `BLAKE3(signer_pubkey)` to the entry's claimed
    /// author/owner. `Err` on any failure; `Ok(None)` never — absence is an
    /// error here (the accept path decides legacy tolerance separately).
    pub fn verify_signed_proof(&self) -> Result<Vec<u8>, String> {
        let wire = self
            .signed_proof
            .as_ref()
            .ok_or_else(|| "entry has no signed_proof envelope".to_string())?;

        // (1) The envelope must wrap the proof this entry actually carries.
        let expected = self
            .state_proof
            .to_bytes()
            .map_err(|e| format!("failed to serialize state_proof: {e}"))?;
        if wire.proof_bytes != expected {
            return Err("signed_proof envelope does not wrap this entry's state_proof".to_string());
        }

        let storage_bytes = bincode::serialize(&self.storage_pointer)
            .map_err(|e| format!("failed to serialize storage_pointer: {e}"))?;
        let reg_bytes = bincode::serialize(&self.registration)
            .map_err(|e| format!("failed to serialize registration: {e}"))?;

        // (2) FALCON-1024 detached signature over BLAKE3(proof_bytes || storage_bytes || reg_bytes || nonce).
        let mut hasher = Hasher::new();
        hasher.update(&wire.proof_bytes);
        hasher.update(&storage_bytes);
        hasher.update(&reg_bytes);
        hasher.update(&wire.nonce);
        let digest = hasher.finalize();

        // FALCON verify via the `NodeSigner` trait method on the concrete
        // identity type (single source of truth for FALCON-1024 verification).
        let ok = <crate::identity::FalconIdentity as hypermesh_lib::NodeSigner>::verify_signature(
            &wire.signer_pubkey,
            digest.as_bytes(),
            &wire.signature,
        )
        .map_err(|e| format!("FALCON verification error: {e}"))?;
        if !ok {
            return Err("FALCON signature verification failed on signed_proof".to_string());
        }

        Ok(wire.signer_pubkey.clone())
    }
}
