// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Records the node writes about itself, its names and its keys.

use tracing::info;
use trustchain::proof_of_state::StateProof;

use crate::assets::core::AssetRegistration;
use crate::blockchain::block::{Block, BlockAssetEntry, StoragePointer};
use crate::blockchain::chain::NodeBlockchain;

impl NodeBlockchain {
    /// Create an asset from raw data and add it as a block.
    pub async fn add_block_with_data(
        &self,
        data: Vec<u8>,
        state_proof: &StateProof,
    ) -> Result<Block, String> {
        use crate::assets::core::asset_id::{
            AssetCategory, AssetData, BaseSystemType, NetworkScope,
        };

        let asset_data = AssetData {
            config: Vec::new(),
            definition: data.clone(),
            metadata: "Block data".to_string().into_bytes(),
        };

        let registration = AssetRegistration::from_asset_data(
            &asset_data,
            NetworkScope::Global,
            AssetCategory::BaseSystem(BaseSystemType::Container),
        );

        let asset_hash = *blake3::hash(&data).as_bytes();

        // Bind the proof to the content hash (signed-to-content invariant, P1).
        let entry = BlockAssetEntry::new_bound(
            asset_hash,
            state_proof,
            StoragePointer::Local {
                path: String::new(),
            },
            registration,
        );

        self.add_block(vec![entry]).await
    }

    /// Register an asset record in this node's BlockMatrix storage container.
    ///
    /// Creates a new block entry containing the [`AssetRegistration`], validates
    /// its lineage and state proof, and appends it to the durability log.
    pub async fn register_asset_record(
        &self,
        registration: AssetRegistration,
        state_proof: &StateProof,
    ) -> Result<Block, String> {
        info!(
            "Registering asset in BlockMatrix at ({},{},{})",
            self.node_coordinate.x, self.node_coordinate.y, self.node_coordinate.z,
        );

        let asset_hash = registration.content_hash;

        // Bind the proof to the content hash (signed-to-content invariant, P1).
        let entry = BlockAssetEntry::new_bound(
            asset_hash,
            state_proof,
            StoragePointer::Genesis,
            registration,
        );

        self.add_block(vec![entry]).await
    }

    /// Register a DNS asset in this node's BlockMatrix storage container.
    ///
    /// Unlike [`register_asset_record`] which uses `StoragePointer::Genesis`,
    /// this stores the serialized DNS record JSON in `StoragePointer::Local`
    /// so that peers receiving the block can extract and resolve the name.
    pub async fn register_dns_asset(
        &self,
        registration: AssetRegistration,
        state_proof: &StateProof,
        dns_json: Vec<u8>,
    ) -> Result<Block, String> {
        info!(
            "Registering DNS asset on blockchain at ({},{},{})",
            self.node_coordinate.x, self.node_coordinate.y, self.node_coordinate.z,
        );

        let asset_hash = registration.content_hash;

        // Store serialized DnsBlockEntry in the path field so receivers
        // can deserialize it without reversing the content hash.
        let dns_payload = String::from_utf8(dns_json).unwrap_or_default();

        // Bind the proof to the content hash (signed-to-content invariant, P1).
        // Note: `asset_hash` is the registration content hash (identifies the
        // DNS asset), NOT `BLAKE3(dns_payload)`; the payload is auxiliary
        // resolver data, so it is not content-addressed by `asset_hash`.
        let entry = BlockAssetEntry::new_bound(
            asset_hash,
            state_proof,
            StoragePointer::Local { path: dns_payload },
            registration,
        );

        self.add_block(vec![entry]).await
    }

    /// Write a key rotation entry to the blockchain as a SUCCESSOR of the
    /// node's identity asset (D5 Part 2 — "node identity is a first-class asset
    /// chain").
    ///
    /// A key rotation is not a new asset; it is the next event in the node's
    /// identity lineage. So the entry carries the SAME `asset_hash` as the
    /// identity asset it extends (`identity_asset_hash` — the content hash of
    /// the genesis `BaseSystem(Identity)` registration, stable across
    /// rotations). The single-write chokepoint's lineage stamping
    /// ([`stamp_asset_lineage`](Self::stamp_asset_lineage)) then chains this
    /// entry onto the identity head (`prev = head.lineage_id`, `asset_seq + 1`),
    /// so the node's identity + every rotation walk as ONE [`AssetLineage`].
    ///
    /// The entry is scoped `Private(NodeFingerprint)` (`network_scope`) — a
    /// node's identity chain belongs to that node — and categorised
    /// `BaseSystem(KeyRotation)`. The serialized `KeyRotationEntry` rides in the
    /// `StoragePointer::Local` payload as auxiliary data (the asset is
    /// content-addressed by `identity_asset_hash`, not by the rotation bytes —
    /// the same pattern as [`register_dns_asset`](Self::register_dns_asset)).
    ///
    /// The caller supplies a real `&StateProof` for the owning node; this method
    /// never fabricates a proof, and `new_bound` re-binds it to
    /// `identity_asset_hash` so the signed-to-content invariant (P1) holds.
    pub async fn add_key_rotation_block(
        &self,
        entry: &trustchain::identity::KeyRotationEntry,
        state_proof: &StateProof,
        identity_asset_hash: [u8; 32],
        network_scope: crate::assets::core::NetworkScope,
    ) -> Result<Block, String> {
        use crate::assets::core::{AssetCategory, AssetData, BaseSystemType};

        let entry_bytes = serde_json::to_vec(entry)
            .map_err(|e| format!("Failed to serialize key rotation entry: {e}"))?;

        // The rotation registration is metadata (category + scope) for a NEW
        // entry in an EXISTING asset's chain; its own content hash is unused as
        // an asset id, because the entry is addressed by `identity_asset_hash`.
        let registration = AssetRegistration::from_asset_data(
            &AssetData {
                config: Vec::new(),
                definition: entry_bytes.clone(),
                metadata: Vec::new(),
            },
            network_scope,
            AssetCategory::BaseSystem(BaseSystemType::KeyRotation),
        );

        // asset_hash = the identity asset being extended, so lineage stamping
        // links this rotation onto the identity head rather than re-rooting a
        // fresh single-entry asset. `new_bound` binds the proof to that hash
        // (signed-to-content, P1); the rotation bytes ride as auxiliary payload.
        let block_entry = BlockAssetEntry::new_bound(
            identity_asset_hash,
            state_proof,
            StoragePointer::Local {
                path: String::from_utf8_lossy(&entry_bytes).to_string(),
            },
            registration,
        );

        self.add_block(vec![block_entry]).await
    }

    /// Register multiple asset records in a single block.
    ///
    /// Useful during genesis to batch all hardware assets into one block.
    pub async fn register_asset_records(
        &self,
        registrations: Vec<AssetRegistration>,
        state_proof: &StateProof,
    ) -> Result<Block, String> {
        if registrations.is_empty() {
            return Err("cannot register empty asset list".to_string());
        }

        info!(
            "Registering {} assets on blockchain at ({},{},{})",
            registrations.len(),
            self.node_coordinate.x,
            self.node_coordinate.y,
            self.node_coordinate.z,
        );

        // Each entry binds the proof to its OWN content hash (signed-to-content
        // invariant, P1) — so every entry carries a distinct `proof_hash`
        // derived over a proof whose `file_hash` equals that entry's asset hash.
        let entries: Vec<BlockAssetEntry> = registrations
            .into_iter()
            .map(|reg| {
                let asset_hash = reg.content_hash;
                BlockAssetEntry::new_bound(asset_hash, state_proof, StoragePointer::Genesis, reg)
            })
            .collect();

        self.add_block(entries).await
    }
}

#[cfg(test)]
#[path = "tests/records.rs"]
mod tests;
