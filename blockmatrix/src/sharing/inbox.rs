// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! InboxStore -- blockchain-backed storage for received share invitations.
//!
//! Invites are registered as blockchain assets (like DNS entries and dashboards)
//! and kept one to a file.
//!
//! When a blockchain reference is available, `add()` registers the invite as
//! an on-chain asset (category `BaseSystem(Invitation)`) following the same
//! pattern used by DNS registration in [`crate::blockchain::mutations`].

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::RwLock;
use tracing::{info, warn};

use super::invite::ShareInvite;
use crate::assets::core::asset_id::{AssetCategory, AssetData, BaseSystemType, NetworkScope};
use crate::assets::core::AssetRegistration;
use crate::blockchain::block::{BlockAssetEntry, StoragePointer};
use crate::blockchain::chain::NodeBlockchain;
use crate::fair_share::{NoRoom, Shares};
use crate::persistence::record_files::RecordFiles;
use trustchain::proof_of_state::StateProof;
use trustchain::proof_of_state::StateProofOps;

/// So much of what others invite to is kept, and an eighth of it from one sender.
const ROOM: u64 = 64 * 1024 * 1024;

/// Blockchain-backed inbox store for share invitations.
///
/// Operates in two modes:
/// - **Standalone** (`new`): files only, no blockchain. What the node uses.
/// - **Blockchain-backed** (`with_blockchain`): Registers invites on-chain
///   AND keeps them in files.
pub struct InboxStore {
    /// Reference to the node's BlockMatrix storage container for asset registration.
    blockchain: Option<Arc<RwLock<NodeBlockchain>>>,
    /// In-memory cache of pending invites.
    invites: Arc<RwLock<HashMap<String, ShareInvite>>>,
    files: RecordFiles,
}

impl InboxStore {
    /// Create a new empty inbox (standalone mode, no blockchain).
    ///
    /// If `data_dir` is `Some`, that is where the files are.
    pub fn new(data_dir: Option<PathBuf>) -> Self {
        Self {
            blockchain: None,
            invites: Arc::new(RwLock::new(HashMap::new())),
            files: RecordFiles::new(data_dir),
        }
    }

    /// Create a new inbox backed by a blockchain.
    ///
    /// Invites added via [`add`] will be registered as on-chain assets
    /// in addition to their files.
    pub fn with_blockchain(
        data_dir: Option<PathBuf>,
        blockchain: Arc<RwLock<NodeBlockchain>>,
    ) -> Self {
        Self {
            blockchain: Some(blockchain),
            invites: Arc::new(RwLock::new(HashMap::new())),
            files: RecordFiles::new(data_dir),
        }
    }

    /// Keep an invite a peer sent us, if there is room for it.
    pub async fn receive(&self, invite: ShareInvite) -> anyhow::Result<()> {
        self.room_for(&invite).await?;
        self.add(invite).await
    }

    async fn room_for(&self, invite: &ShareInvite) -> Result<(), NoRoom> {
        let charged = |i: &ShareInvite| i.kept_bytes();
        let held: Shares = {
            let map = self.invites.read().await;
            map.values()
                .map(|i| (i.sender_node_id.as_str(), charged(i)))
                .collect()
        };
        let more = [(invite.sender_node_id.as_str(), charged(invite))];
        held.admit(&more.into_iter().collect(), ROOM)
    }

    /// Add (or replace) an invite in the inbox.
    ///
    /// 1. Stores in memory cache.
    /// 2. Registers as blockchain asset (if blockchain available).
    /// 3. Writes its file.
    pub async fn add(&self, invite: ShareInvite) -> anyhow::Result<()> {
        let id = invite.invite_id.clone();
        self.invites.write().await.insert(id, invite.clone());

        // Register on blockchain (best-effort for alpha)
        if let Some(ref bc) = self.blockchain {
            if let Err(e) = self.register_invite_asset(&invite, bc).await {
                warn!(
                    invite_id = %invite.invite_id,
                    "Failed to register invite on blockchain (continuing with its file): {e}"
                );
            }
        }

        self.files.write(&invite.invite_id, &invite)
    }

    /// List all invites, sorted by `created_at` descending (newest first).
    pub async fn list(&self) -> Vec<ShareInvite> {
        let map = self.invites.read().await;
        let mut items: Vec<ShareInvite> = map.values().cloned().collect();
        items.sort_by_key(|invite| std::cmp::Reverse(invite.created_at));
        items
    }

    /// Get a single invite by ID.
    pub async fn get(&self, invite_id: &str) -> Option<ShareInvite> {
        self.invites.read().await.get(invite_id).cloned()
    }

    /// Remove and return an invite by ID.
    pub async fn remove(&self, invite_id: &str) -> Option<ShareInvite> {
        let removed = self.invites.write().await.remove(invite_id);
        if removed.is_some() {
            if let Err(e) = self.files.remove(invite_id) {
                warn!("The file of an invite that is gone could not be removed: {e}");
            }
        }
        removed
    }

    /// Number of invites in the inbox.
    pub async fn count(&self) -> usize {
        self.invites.read().await.len()
    }

    /// Load the invites of an earlier run, merging into current state.
    pub async fn load(&self) {
        let mut map = self.invites.write().await;
        for invite in self.files.read::<ShareInvite>() {
            map.insert(invite.invite_id.clone(), invite);
        }
    }

    /// Register an invite as a blockchain asset, following the DNS pattern.
    ///
    /// Creates a `BlockAssetEntry` with `BaseSystemType::Invitation` and
    /// stores the JSON-serialized invite in `StoragePointer::Local`
    /// (matching the DNS registration pattern in `mutations.rs`).
    async fn register_invite_asset(
        &self,
        invite: &ShareInvite,
        blockchain: &Arc<RwLock<NodeBlockchain>>,
    ) -> anyhow::Result<()> {
        // Serialize invite to JSON for the storage pointer payload
        // (matches DNS pattern which stores JSON in StoragePointer::Local)
        let invite_json = serde_json::to_string(invite)
            .map_err(|e| anyhow::anyhow!("Failed to serialize invite: {e}"))?;
        let invite_bytes = invite_json.as_bytes();

        // Build AssetRegistration with Invitation category
        let asset_data = AssetData {
            config: Vec::new(),
            definition: invite_bytes.to_vec(),
            metadata: format!("ShareInvite:{}", invite.invite_id).into_bytes(),
        };
        let registration = AssetRegistration::from_asset_data(
            &asset_data,
            NetworkScope::Global,
            AssetCategory::BaseSystem(BaseSystemType::Invitation),
        );

        // Add the block to the blockchain
        let chain = blockchain.read().await;

        // Generate a REAL PoS proof from this node's own identity, derived
        // deterministically from its matrix coordinate (R1: hardware-assessed).
        let node_id = crate::bootstrap::node_id(chain.node_coordinate());
        let state_proof = StateProof::generate_from_network(&node_id)
            .await
            .map_err(|e| anyhow::anyhow!("state proof generation: {e}"))?;

        // Bind the proof to the content hash (signed-to-content invariant, P1).
        let asset_hash = registration.content_hash;

        // Store serialized invite JSON in the path field (same as DNS pattern)
        let entry = BlockAssetEntry::new_bound(
            asset_hash,
            &state_proof,
            StoragePointer::Local { path: invite_json },
            registration,
        );

        match chain.add_block(vec![entry]).await {
            Ok(block) => {
                info!(
                    invite_id = %invite.invite_id,
                    block_index = block.index,
                    "Registered invite as blockchain asset"
                );
                Ok(())
            }
            Err(e) => Err(anyhow::anyhow!("Failed to add invite block: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_invite(id: &str, created_at: i64) -> ShareInvite {
        ShareInvite::new(
            id.into(),
            "asset-1".into(),
            "sender".into(),
            None,
            "recipient".into(),
            "file.bin".into(),
            1024,
            4,
            b"[]".to_vec(),
            created_at,
        )
    }

    #[tokio::test]
    async fn test_inbox_add_list_remove() {
        let store = InboxStore::new(None);

        store.add(make_invite("a", 100)).await.expect("test: add a");
        store.add(make_invite("b", 200)).await.expect("test: add b");

        let list = store.list().await;
        assert_eq!(list.len(), 2);
        // Newest first
        assert_eq!(list[0].invite_id, "b");
        assert_eq!(list[1].invite_id, "a");

        let got = store.get("a").await;
        assert!(got.is_some());
        assert_eq!(got.expect("test: get a").invite_id, "a");

        let removed = store.remove("a").await;
        assert!(removed.is_some());
        assert_eq!(store.count().await, 1);

        assert!(store.get("a").await.is_none());
    }

    #[tokio::test]
    async fn test_inbox_count() {
        let store = InboxStore::new(None);
        assert_eq!(store.count().await, 0);

        store.add(make_invite("x", 10)).await.expect("test: add");
        assert_eq!(store.count().await, 1);

        store.add(make_invite("y", 20)).await.expect("test: add");
        assert_eq!(store.count().await, 2);

        store.remove("x").await;
        assert_eq!(store.count().await, 1);
    }

    #[tokio::test]
    async fn an_inbox_opened_again_has_what_was_not_removed() {
        let dir = tempfile::tempdir().expect("test: tempdir");
        let folder = dir.path().join("inbox");
        let store = InboxStore::new(Some(folder.clone()));
        store.load().await;
        for id in ["p1", "p2"] {
            store.add(make_invite(id, 300)).await.expect("test: add");
        }
        store.remove("p1").await.expect("test: it is there");

        let store = InboxStore::new(Some(folder));
        store.load().await;
        assert_eq!(store.count().await, 1);
        assert!(store.get("p2").await.is_some());
    }

    #[tokio::test]
    async fn one_sender_cannot_fill_the_inbox() {
        let store = InboxStore::new(None);
        let large = |id: &str, sender: &str| ShareInvite {
            sender_node_id: sender.into(),
            shard_map_json: vec![0; 1024 * 1024],
            ..make_invite(id, 100)
        };
        for n in 0..7 {
            let invite = large(&n.to_string(), "a");
            store.receive(invite).await.expect("test: room");
        }
        let refused = store.receive(large("7", "a")).await;
        let why = refused.expect_err("test: more than a's share").to_string();
        assert!(why.contains("no more for you"), "{why}");
        store.receive(large("8", "b")).await.expect("test: b's own");
    }

    #[tokio::test]
    async fn test_inbox_with_blockchain_constructor() {
        // Verify with_blockchain constructor works
        use crate::matrix::coordinate::MatrixCoordinate;
        let coord = MatrixCoordinate::new(1, 1, 1).expect("test: coord");
        let chain = Arc::new(RwLock::new(NodeBlockchain::new(coord)));
        let store = InboxStore::with_blockchain(None, chain);
        assert_eq!(store.count().await, 0);
        assert!(store.blockchain.is_some());
    }

    #[tokio::test]
    async fn test_inbox_blockchain_registration() {
        use crate::matrix::coordinate::MatrixCoordinate;
        let coord = MatrixCoordinate::new(2, 2, 2).expect("test: coord");
        let chain = Arc::new(RwLock::new(NodeBlockchain::new(coord)));

        let store = InboxStore::with_blockchain(None, chain.clone());
        store
            .add(make_invite("bc1", 500))
            .await
            .expect("test: add with blockchain");

        // Verify the invite was registered on-chain
        let bc = chain.read().await;
        let height = bc.get_height().await;
        // Genesis block is at index 0, invite should be at index 1
        assert!(
            height >= 1,
            "Blockchain should have at least 1 block after invite registration"
        );

        let block = bc.get_block(1).await;
        assert!(block.is_some(), "Block 1 should exist");
        let block = block.expect("test: block exists");
        assert_eq!(block.entries.len(), 1);
        assert_eq!(
            block.entries[0].registration.category,
            AssetCategory::BaseSystem(BaseSystemType::Invitation),
        );
    }
}
