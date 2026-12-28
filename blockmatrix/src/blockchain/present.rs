// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Which of this node's assets its peers learn about.
//!
//! Nodes share no chain: each presents its own assets' chains, and a peer
//! verifies and files them ([`super::accept`]). What stays here is anything
//! that only concerns this node.

use super::accept::PresentedAssetChain;
use super::block::{BlockAssetEntry, StoragePointer};
use super::chain::NodeBlockchain;
use crate::assets::core::{AssetCategory, AssetRegistration, NetworkScope};

/// Whose asset chains a node presents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presents {
    /// Only the assets this node authored.
    Own,
    /// Those, and the ones it received: what a reflector does.
    OwnAndReceived,
}

impl NodeBlockchain {
    /// Every asset that could be presented, with the sequence number of its
    /// newest entry. Cheap: nothing is judged or copied yet.
    pub async fn asset_heads(&self, presents: Presents) -> Vec<([u8; 32], u64)> {
        let index = self.asset_index.read().await;
        let mut heads: Vec<_> = index
            .asset_hashes()
            .filter_map(|asset| Some((*asset, index.asset_high_water(asset)?.seq)))
            .collect();
        if presents == Presents::OwnAndReceived {
            let received = self.received_chains.read().await;
            heads.extend(received.asset_hashes().filter_map(|asset| {
                let head = received.entries(asset).last()?;
                (!index.has_ever_seen_asset(asset)).then(|| (*asset, head.asset_seq()))
            }));
        }
        heads
    }

    /// The chain of `asset_hash` as peers may see it, or `None` if it stays here.
    ///
    /// An asset on our own chain is presented only if `node_id` authored its
    /// newest entry: a registration copied from the node we fetched from is
    /// for that node to present.
    pub async fn presentable_chain(
        &self,
        asset_hash: &[u8; 32],
        node_id: &str,
    ) -> Option<PresentedAssetChain> {
        let own = self.has_ever_seen_asset(asset_hash).await;
        let entries = self.asset_lineage(asset_hash).await.entries;
        let head = entries.last()?;
        if own && author(head) != node_id {
            return None;
        }
        // A pruned chain has lost its beginning, and no peer could verify it.
        let whole = entries
            .first()
            .is_some_and(BlockAssetEntry::is_asset_genesis);
        let shown = whole && entries.iter().all(is_shareable);
        shown.then(|| PresentedAssetChain::new(*asset_hash, entries))
    }
}

/// The node id of the node that signed `entry`.
pub fn author(entry: &BlockAssetEntry) -> &str {
    &entry.state_proof.stake_proof.stake_holder_id
}

/// Whether peers may see `entry`.
///
/// - Sharded: the asset was stored to be distributed.
/// - Genesis: the registration is the data. Shown for application assets, but
///   not for system ones, which describe this machine; two identical machines
///   have the same CPU asset.
/// - Local: the data itself sits in the entry (a message, an invite, a session
///   audit, a name), so it is not shown. A type or a package that this node
///   published is the exception: peers need the one to read assets of that type,
///   and the other to install it.
pub fn is_shareable(entry: &BlockAssetEntry) -> bool {
    let shareable = match &entry.storage_pointer {
        StoragePointer::Sharded { .. } => true,
        StoragePointer::Genesis => {
            matches!(entry.registration.category, AssetCategory::Application(_))
        }
        StoragePointer::Local { .. } => is_published(&entry.registration),
    };
    shareable && entry.signed_proof.is_some()
}

/// Types and packages are published under their node's name. The system types are not: every node
/// defines the same ones for itself.
fn is_published(registration: &AssetRegistration) -> bool {
    let from_catalog =
        registration.category.is_type_definition() || registration.category.is_package();
    from_catalog && matches!(registration.network_scope, NetworkScope::Private(_))
}

#[cfg(test)]
#[path = "tests/present.rs"]
mod tests;
