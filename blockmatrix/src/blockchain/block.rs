// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Block implementation for every-node-blockchain architecture
//!
//! Each block belongs to a specific node's independent blockchain.
//! NO merkle tree consolidation across nodes - fundamental design principle.
//!
//! Block structure:
//! ```text
//! Block_i = {
//!     prev_hash,
//!     entries: [
//!         { hA, hπ, state_proof, ptr },
//!         ...
//!     ]
//! }
//! block_hash_i = BLAKE3(Block_i)
//! ```
//!
//! - `hA` = BLAKE3(Brotli(Asset)) — content hash of the compressed asset
//! - `hπ` = BLAKE3(StateProof) — proof integrity hash
//! - `state_proof` — the full four-proof authentication (WHO/WHEN/WHERE/WHAT)
//! - `ptr` — storage pointer (local path or shard placements)
//!
//! Timestamp and node coordinate are NOT block fields — they live inside
//! the state proof (PoTime = WHEN, PoSpace = WHERE).
//!
//! Ledger secures integrity. Storage layer holds data.

use blake3::Hasher;
use serde::{Deserialize, Serialize};
use std::fmt;

use crate::assets::core::AssetRegistration;
use crate::matrix::coordinate::MatrixCoordinate;
use crate::proof_of_state::genesis_proof::{
    generate_genesis_proof, GenesisEpoch, HardwareAssessment,
};
use trustchain::proof_of_state::StateProof;

mod entry;
pub use entry::{bind_proof_to_asset, BlockAssetEntry, StoragePointer};

/// Lightweight block header for chain integrity verification.
///
/// Nodes store headers for blocks they don't fully participate in,
/// enabling selective chain reconstruction without full block data.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BlockHeader {
    /// Block index in the chain
    pub index: u64,
    /// This block's hash (BLAKE3 hex)
    pub hash: String,
    /// Hash of the previous block (BLAKE3 hex)
    pub previous_hash: String,
    /// BLAKE3 hash of the serialized entries, proving header matches block content.
    pub entries_hash: [u8; 32],
    /// Number of asset entries in the block
    pub entry_count: usize,
}

impl BlockHeader {
    /// Verify that this header chains to the given previous header.
    pub fn chains_to(&self, previous: &BlockHeader) -> bool {
        self.previous_hash == previous.hash && self.index == previous.index + 1
    }
}

/// A block in a node's independent blockchain.
///
/// The block is purely: hash linkage + asset entries.
/// All metadata (timestamp, location) lives in the state proofs.
/// Same content = same hash = same block. No nonce, no timestamp on the block itself.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Block {
    /// Block index in this node's chain
    pub index: u64,

    /// Hash of the previous block in THIS node's chain (BLAKE3 hex)
    pub previous_hash: String,

    /// This block's hash (BLAKE3 hex)
    pub hash: String,

    /// Asset entries: each contains { hA, hπ, state_proof, ptr, registration }
    pub entries: Vec<BlockAssetEntry>,
}

impl Block {
    /// Create a new block from asset entries.
    pub fn new(index: u64, entries: Vec<BlockAssetEntry>, previous_hash: String) -> Self {
        assert!(!entries.is_empty(), "Block must contain at least one entry");

        let mut block = Block {
            index,
            previous_hash,
            hash: String::new(),
            entries,
        };

        block.hash = block.calculate_hash();
        block
    }

    /// Create the genesis block for a node (coordinate-only path).
    ///
    /// Genesis entries use `StoragePointer::Genesis` and a hardware-assessed
    /// StateProof (self-authorized — sovereignty from boot). The device
    /// fingerprint is captured UNCONDITIONALLY from the OS; the genesis node
    /// ID is `genesis_<device_fingerprint_short>` when no canonical FALCON
    /// identity is supplied.
    ///
    /// Prefer [`Block::genesis_with_identity`] on the real boot path so the
    /// collapsed `BLAKE3(falcon_pubkey)` node ID flows into every proof.
    ///
    /// Per R1: hardware assessed, not self-reported.
    /// Per section 8.2: "Usage IS verification."
    pub fn genesis(node_coordinate: MatrixCoordinate) -> Self {
        Self::build_genesis_block(node_coordinate, None, GenesisEpoch::now())
    }

    /// Create the genesis block bound to a canonical device identity.
    ///
    /// `device_node_id` is the collapsed canonical node ID
    /// (`BLAKE3(falcon_pubkey)` hex). It becomes `PoStake.stake_holder_id`,
    /// `PoSpace.node_id`, and `PoWork.owner_id`, collapsing the three
    /// historical node IDs into one. The device fingerprint (from the OS) is
    /// folded into all four proofs; the genesis label is
    /// `genesis_<device_node_id>`.
    pub fn genesis_with_identity(node_coordinate: MatrixCoordinate, device_node_id: &str) -> Self {
        Self::genesis_with_identity_at(node_coordinate, device_node_id, GenesisEpoch::now())
    }

    /// [`genesis_with_identity`](Self::genesis_with_identity) with an EXPLICIT
    /// genesis epoch (S3.0/B2).
    ///
    /// This is the reproducible form: given the same device, coordinate,
    /// identity and epoch it yields the same block, byte for byte. The live
    /// daemon calls it with `GenesisEpoch::now()` at first boot — one explicit
    /// clock read, recorded on-chain — instead of scattering `SystemTime::now()`
    /// through the four proofs.
    pub fn genesis_with_identity_at(
        node_coordinate: MatrixCoordinate,
        device_node_id: &str,
        epoch: GenesisEpoch,
    ) -> Self {
        Self::build_genesis_block(node_coordinate, Some(device_node_id), epoch)
    }

    /// Build a genesis block from an EXPLICIT hardware assessment and epoch —
    /// no OS probe, no clock read (S3.0/B2).
    ///
    /// This is the purely functional core: everything the block depends on is
    /// an argument, which is what makes "two nodes, identical inputs, identical
    /// genesis" a checkable property rather than an aspiration.
    pub fn genesis_from_assessment(hw: &HardwareAssessment, epoch: GenesisEpoch) -> Self {
        Self::assemble_genesis(hw.coordinate, generate_genesis_proof(hw, epoch), epoch)
    }

    fn build_genesis_block(
        node_coordinate: MatrixCoordinate,
        device_node_id: Option<&str>,
        epoch: GenesisEpoch,
    ) -> Self {
        let state_proof = Self::build_genesis_proof(node_coordinate, device_node_id, epoch);
        Self::assemble_genesis(node_coordinate, state_proof, epoch)
    }

    /// Assemble the genesis block from a coordinate and its (already built)
    /// state proof. Shared by every genesis constructor so the entry shape and
    /// content binding are defined exactly once.
    fn assemble_genesis(
        node_coordinate: MatrixCoordinate,
        state_proof: StateProof,
        epoch: GenesisEpoch,
    ) -> Self {
        // B2: the registration is stamped with the genesis epoch, not the live
        // clock — its metadata feeds `content_hash` and its `creation_timestamp`
        // feeds `to_string()`, so both reach the block hash.
        let genesis_reg = AssetRegistration::genesis_at(node_coordinate, epoch.as_system_time());
        let content_hash = {
            let serialized = genesis_reg.to_string();
            *blake3::hash(serialized.as_bytes()).as_bytes()
        };

        // Bind the genesis proof to the genesis asset's content hash so the
        // signed-to-content invariant holds from block 0 (P1). `new_bound`
        // sets `space_proof.file_hash = hex(content_hash)` and derives
        // `proof_hash` over the bound proof.
        let genesis_entry = BlockAssetEntry::new_bound(
            content_hash,
            &state_proof,
            StoragePointer::Genesis,
            genesis_reg,
        );

        Block::new(
            0,
            vec![genesis_entry],
            String::from("0000000000000000000000000000000000000000000000000000000000000000"),
        )
    }

    /// Build a StateProof for the genesis block from real hardware.
    ///
    /// Attempts OS hardware detection (which also captures the device
    /// fingerprint); falls back to safe defaults that still satisfy
    /// `StateRequirements::default()` for R13-compliant devices. The genesis
    /// node ID is the canonical device node ID when supplied, otherwise
    /// `genesis_<fingerprint_short>` (still device-bound, not coord-derived).
    fn build_genesis_proof(
        coordinate: MatrixCoordinate,
        device_node_id: Option<&str>,
        epoch: GenesisEpoch,
    ) -> StateProof {
        match crate::create_os_abstraction() {
            Ok(os) => {
                let node_id = device_node_id.map(|s| s.to_string()).unwrap_or_else(|| {
                    let fp = os.device_fingerprint();
                    format!("genesis_{}", hypermesh_lib::shorten(&fp.hex(), 16))
                });
                let hw = HardwareAssessment::from_os(os.as_ref(), &node_id, coordinate);
                generate_genesis_proof(&hw, epoch)
            }
            Err(_) => {
                // Fallback: no OS access — synthesize an empty (zero-source)
                // fingerprint. Capture still "happens" (records zero sources);
                // enforcement gates elsewhere refuse to trust it.
                let device_fingerprint =
                    crate::os_integration::DeviceFingerprint::compose(Default::default());
                let node_id = device_node_id.map(|s| s.to_string()).unwrap_or_else(|| {
                    format!(
                        "genesis_({},{},{})",
                        coordinate.x, coordinate.y, coordinate.z
                    )
                });
                let hw = HardwareAssessment {
                    cpu_cores: num_cpus::get() as u32,
                    cpu_mhz: 1000,
                    memory_bytes: 4 * 1024 * 1024 * 1024,
                    storage_bytes: 50 * 1024 * 1024 * 1024,
                    storage_available_bytes: 25 * 1024 * 1024 * 1024,
                    node_id,
                    coordinate,
                    device_fingerprint,
                    disk_serial: None,
                };
                generate_genesis_proof(&hw, epoch)
            }
        }
    }

    /// Compute the BLAKE3 hash of all entries (deterministic commitment).
    ///
    /// Hashes the concatenation of `entry_commitment()` for each entry.
    /// This is deterministic and cryptographically authenticates all proofs and metadata.
    pub fn compute_entries_hash(&self) -> [u8; 32] {
        let mut hasher = Hasher::new();
        for entry in &self.entries {
            hasher.update(&entry.entry_commitment());
        }
        *hasher.finalize().as_bytes()
    }

    /// Extract a lightweight header from this block.
    pub fn header(&self) -> BlockHeader {
        BlockHeader {
            index: self.index,
            hash: self.hash.clone(),
            previous_hash: self.previous_hash.clone(),
            entries_hash: self.compute_entries_hash(),
            entry_count: self.entries.len(),
        }
    }

    /// Verify that this block matches a given header.
    pub fn verify_against_header(&self, header: &BlockHeader) -> bool {
        self.index == header.index
            && self.hash == header.hash
            && self.previous_hash == header.previous_hash
            && self.entries.len() == header.entry_count
            && self.compute_entries_hash() == header.entries_hash
    }

    /// Calculate the hash of this block using BLAKE3.
    ///
    /// `block_hash = BLAKE3(index || prev_hash || entry_commitments...)`
    pub fn calculate_hash(&self) -> String {
        let mut hasher = Hasher::new();

        hasher.update(&self.index.to_le_bytes());
        hasher.update(self.previous_hash.as_bytes());

        for entry in &self.entries {
            hasher.update(&entry.entry_commitment());
        }

        format!("{}", hasher.finalize())
    }

    /// Verify the block's hash is correct
    pub fn verify_hash(&self) -> bool {
        self.hash == self.calculate_hash()
    }

    /// Check if this is a genesis block
    pub fn is_genesis(&self) -> bool {
        self.index == 0
            && self.previous_hash
                == "0000000000000000000000000000000000000000000000000000000000000000"
    }

    /// Get the block size in bytes (estimate)
    pub fn size(&self) -> usize {
        8 + // index
        64 + // previous_hash
        64 + // hash
        self.entries.len() * (32 + 32 + 256 + 64) // entry estimate (hA + hπ + proof + ptr)
    }

    /// Get asset registrations from entries (compatibility helper)
    pub fn get_assets(&self) -> Vec<&AssetRegistration> {
        self.entries.iter().map(|e| &e.registration).collect()
    }

    /// Get the number of asset entries
    pub fn asset_count(&self) -> usize {
        self.entries.len()
    }

    /// Check if this block's recorded matrix cell matches the given coordinate.
    ///
    /// Device-auth invariant: under device-bound genesis, `PoSpace.node_id`
    /// is the DEVICE identity (not the coordinate). The cell is a DERIVED
    /// attribute recorded inside `PoSpace.storage_path` as `#cell=(x,y,z)`
    /// (see `genesis_proof::build_space_proof`). This method checks that
    /// derived cell.
    ///
    /// It also accepts the legacy encoding (`PoSpace.node_id == "(x,y,z)"`)
    /// so blocks produced before the device-auth binding still validate —
    /// keeping the change reversible and back-compatible.
    pub fn belongs_to_node(&self, node_coordinate: &MatrixCoordinate) -> bool {
        let Some(first) = self.entries.first() else {
            return false;
        };
        let coord_str = format!(
            "({},{},{})",
            node_coordinate.x, node_coordinate.y, node_coordinate.z
        );
        let space = &first.state_proof.space_proof;
        // Preferred: derived cell recorded in storage_path (`#cell=(x,y,z)`).
        let cell_marker = format!("#cell={coord_str}");
        space.storage_path.contains(&cell_marker)
            // Legacy: coordinate stored directly as the PoSpace node_id.
            || space.node_id == coord_str
    }
}

impl fmt::Display for Block {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Block #{} | {} entries | Hash: {}...{}",
            self.index,
            self.entries.len(),
            hypermesh_lib::shorten(&self.hash, 8),
            &self.hash[self.hash.len().saturating_sub(8)..]
        )
    }
}

#[cfg(test)]
#[path = "tests/block.rs"]
mod tests;
