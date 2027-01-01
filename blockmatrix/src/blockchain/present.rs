// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Which of this node's assets its peers learn about.
//!
//! Nodes share no chain: each presents its own assets' chains, and a peer
//! verifies and files them ([`super::accept`]).
//!
//! Nothing is for others unless it [is public](is_public). The nodes that an
//! owner shares a private asset with get its chain from the owner, together
//! with its key (`network::asset_keys`).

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
    ///
    /// They are in the order of their newest entries, so that a peer hears of
    /// the files of a package's version before it hears of the version.
    pub async fn asset_heads(&self, presents: Presents) -> Vec<([u8; 32], u64)> {
        let index = self.asset_index.read().await;
        let mut own: Vec<_> = index
            .asset_hashes()
            .filter_map(|asset| Some((*asset, index.asset_high_water(asset)?.seq)))
            .collect();
        own.sort_by_cached_key(|(asset, _)| {
            let newest = index.asset_head(asset);
            newest.map(|entry| (entry.block_index, entry.entry_ix))
        });
        if presents == Presents::Own {
            return own;
        }
        let received = self.received_chains.read().await;
        let others = received
            .asset_hashes()
            .filter(|asset| !index.has_ever_seen_asset(asset));
        let mut others: Vec<_> = others
            .filter_map(|asset| {
                let newest = received.entries(asset).last()?;
                let written = newest.state_proof.time_proof.time_verification_timestamp;
                Some((written, (*asset, newest.asset_seq())))
            })
            .collect();
        others.sort();
        own.extend(others.into_iter().map(|(_, head)| head));
        own
    }

    /// The chain of `asset_hash` as all peers may see it, or `None` if it stays here.
    pub async fn presentable_chain(
        &self,
        asset_hash: &[u8; 32],
        node_id: &str,
    ) -> Option<PresentedAssetChain> {
        let chain = self.whole_chain(asset_hash, node_id).await?;
        let shown = |entry| is_shareable(entry) && is_public(entry);
        chain.entries.iter().all(shown).then_some(chain)
    }

    /// The chain of a private asset of this node's, for those it is shared with.
    pub async fn private_chain(
        &self,
        asset_hash: &[u8; 32],
        node_id: &str,
    ) -> Option<PresentedAssetChain> {
        let chain = self.whole_chain(asset_hash, node_id).await?;
        let ours = chain.head().is_some_and(|head| author(head) == node_id);
        (ours && chain.entries.iter().all(is_shareable)).then_some(chain)
    }

    /// An asset on our own chain counts only if `node_id` authored its newest
    /// entry: a registration copied from the node we fetched from is for that
    /// node to present.
    async fn whole_chain(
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
        whole.then(|| PresentedAssetChain::new(*asset_hash, entries))
    }
}

/// The node id of the node that signed `entry`.
pub fn author(entry: &BlockAssetEntry) -> &str {
    &entry.state_proof.stake_proof.stake_holder_id
}

/// Whether everybody may know of `entry`: it was stored as public, or published. This is the one
/// rule that lets a node show an asset, name its shards to others, or look for them with others.
/// Of anything else nobody is told that it exists, but for whom its owner shares it with.
pub fn is_public(entry: &BlockAssetEntry) -> bool {
    let registration = &entry.registration;
    registration.network_scope == NetworkScope::Global || is_published(registration)
}

/// Whether `entry` may leave this node at all: to everybody if it [is public](is_public), and
/// otherwise to whom it is shared with.
///
/// - Sharded: the asset was stored to be distributed.
/// - Genesis: the registration is the data. Shown for application assets, but
///   not for system ones, which describe this machine; two identical machines
///   have the same CPU asset.
/// - Local: the data itself sits in the entry (a message, an invite, a session
///   audit, a name, an exchange), so it is not shown. What this node published
///   is the exception: a type, which peers need to read assets of that type, a
///   package, which they may install, and a price.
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

/// Types, packages and prices are published under their node's name. The system types are not: every node
/// defines the same ones for itself.
fn is_published(registration: &AssetRegistration) -> bool {
    let category = &registration.category;
    let for_all = category.is_type_definition()
        || category.is_package()
        || *category == AssetCategory::price();
    for_all && matches!(registration.network_scope, NetworkScope::Private(_))
}

#[cfg(test)]
#[path = "tests/present.rs"]
mod tests;
