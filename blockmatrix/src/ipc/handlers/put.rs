// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The one way an asset gets into a node: `store` brings a file, `asset.write`
//! a value of a type.
//!
//! Compress, encrypt if private, split into shards, keep them on disk, record
//! the asset on the chain, send the shards to peers. The caller chooses two
//! things per asset, independent of each other: who can read it (private or
//! public) and who learns of it (this device or the network).

use std::collections::HashMap;

use anyhow::Context;
use hypermesh_lib::{AccessScope, BlockchainScope, ContentHash, PrivacyMode};
use serde::Serialize;
use trustchain::proof_of_state::{StateProof, StateProofOps};

use crate::assets::core::{
    AssetCategory, AssetData, AssetRegistration, NetworkScope, NodeFingerprint,
};
use crate::assets::pipeline::{Asset, AssetPipeline, PipelineInputMetadata, ProcessedAsset, Shard};
use crate::blockchain::block::{BlockAssetEntry, StoragePointer};
use crate::blockchain::present::author;
use crate::distribution::ShardPlacement;
use crate::ipc::protocol::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use crate::ipc::state::DaemonState;
use crate::matrix::coordinate::MatrixCoordinate;
use crate::network::placement::{place_shards, Held};
use crate::network::shard_distribution::distribute_to_peers;
use crate::network::NetworkNode;
use crate::sharing::retrieve::LARGEST_UNKNOWN;
use crate::sharing::shard_holders::Holders;
use crate::sharing::shard_map::ShardMap;

/// Who can read an asset, and who learns of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Controls {
    privacy: PrivacyMode,
    scope: BlockchainScope,
}

impl Controls {
    /// Anyone can read it, and the network learns of it.
    pub(super) const FOR_EVERYONE: Self = Self {
        privacy: PrivacyMode::PUBLIC,
        scope: BlockchainScope::Network,
    };

    /// The `privacy` and `scope` a caller gave. Without them an asset is as
    /// private as the node, and goes to the network.
    pub(super) fn from_params(
        params: &serde_json::Value,
        state: &DaemonState,
    ) -> Result<Self, RpcError> {
        // An anonymous node's assets are public ones: anyone can read them.
        let as_node = match state.privacy_mode.scope {
            AccessScope::Bounded => PrivacyMode::PRIVATE,
            AccessScope::Unbounded => PrivacyMode::PUBLIC,
        };
        let privacy = [
            ("private", PrivacyMode::PRIVATE),
            ("public", PrivacyMode::PUBLIC),
        ];
        let scope = [
            ("network", BlockchainScope::Network),
            ("device", BlockchainScope::Device),
        ];
        Ok(Self {
            privacy: one_of(params, "privacy", privacy, as_node)?,
            scope: one_of(params, "scope", scope, BlockchainScope::Network)?,
        })
    }

    /// Those an asset was recorded with.
    fn recorded(entry: &BlockAssetEntry) -> Self {
        let public = entry.registration.network_scope == NetworkScope::Global;
        let on_network = matches!(entry.storage_pointer, StoragePointer::Sharded { .. });
        Self {
            privacy: if public {
                PrivacyMode::PUBLIC
            } else {
                PrivacyMode::PRIVATE
            },
            scope: if on_network {
                BlockchainScope::Network
            } else {
                BlockchainScope::Device
            },
        }
    }

    pub(super) fn is_private(self) -> bool {
        self.privacy.scope == AccessScope::Bounded
    }

    fn privacy_name(self) -> &'static str {
        if self.is_private() {
            "private"
        } else {
            "public"
        }
    }

    fn scope_name(self) -> &'static str {
        match self.scope {
            BlockchainScope::Device => "device",
            BlockchainScope::Network => "network",
        }
    }
}

fn one_of<T: Copy>(
    params: &serde_json::Value,
    name: &str,
    choices: [(&str, T); 2],
    otherwise: T,
) -> Result<T, RpcError> {
    let given = &params[name];
    if given.is_null() {
        return Ok(otherwise);
    }
    let chosen = choices.iter().find(|(word, _)| given == word);
    chosen.map(|(_, value)| *value).ok_or_else(|| {
        let [(first, _), (second, _)] = choices;
        invalid(format!("'{name}' must be '{first}' or '{second}'"))
    })
}

/// An asset on its way in.
pub(super) struct NewAsset {
    pub(super) name: String,
    pub(super) content_type: &'static str,
    pub(super) data: Vec<u8>,
    /// What peers see it as, unless it is private.
    pub(super) category: AssetCategory,
    pub(super) controls: Controls,
}

/// What became of an asset.
#[derive(Debug, Serialize)]
pub(super) struct Stored {
    asset_id: String,
    privacy: &'static str,
    scope: &'static str,
    /// It was here already, with the same controls, and nothing was written.
    already_stored: bool,
    original_size: usize,
    shard_count: usize,
    shard_hashes: Vec<String>,
    /// The block of this node's chain that records it.
    registered_block: u64,
    /// Where in the matrix its shards were placed. This node keeps all of them too.
    placements: Vec<Placed>,
    distributed: Distributed,
    /// How many linked nodes know of it by now. Others hear of it from them, or from this node.
    /// Nobody is told of a private asset.
    known_by: usize,
    /// That others may not find it, although it was stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
}

#[derive(Debug, Serialize)]
struct Placed {
    shard: usize,
    node_id: String,
    coordinate: MatrixCoordinate,
    /// Whether that node has it now.
    sent: bool,
}

#[derive(Debug, Default, Serialize)]
struct Distributed {
    sent: usize,
    failed: usize,
    /// What the peers said that did not take a shard.
    reasons: Vec<String>,
}

/// Store `asset` as this node.
pub(super) async fn put(state: &DaemonState, asset: NewAsset) -> Result<Stored, RpcError> {
    let controls = asset.controls;
    let for_all = !controls.is_private() && controls.scope == BlockchainScope::Network;
    if for_all && asset.data.len() > LARGEST_UNKNOWN {
        return Err(invalid(
            "a public asset can have 1 GiB on the network: other nodes refuse a larger one",
        ));
    }
    let keys = state.keys();
    let id = |private| keys.asset_id(&asset.data, private).map_err(internal);
    let hash = id(controls.is_private())?;
    for id in [hash, id(!controls.is_private())?] {
        if let Some(stored) = already_stored(state, &id, controls).await? {
            return Ok(stored);
        }
    }
    let (category, name) = (asset.category.clone(), asset.name.clone());
    let processed = process(asset, &hash).await.map_err(internal)?;
    let map = save(state, &processed, &name, controls).map_err(internal)?;
    let hash_of = |shard: &Shard| ContentHash(*blake3::hash(&shard.data).as_bytes());
    let hashes: Vec<ContentHash> = processed.shards.iter().map(hash_of).collect();
    let (peers, placements) = place(state, &processed, controls).await;
    let pointer = pointer(&map, controls, &hashes, &placements);
    // Recorded before a peer gets a shard: the record is what authorizes
    // serving one, here and at a peer that passes it on.
    let registered_block = record(state, hash, category, pointer, controls).await?;
    let (placements, distributed) = match controls.scope {
        BlockchainScope::Device => Default::default(),
        BlockchainScope::Network => {
            for (hash, shard) in hashes.into_iter().zip(&processed.shards) {
                state.shard_store.store(hash, shard.data.clone()).await;
            }
            let given = distribute(state, &processed, controls, placements, peers).await;
            note_holders(state, &map, controls, &given.0);
            given
        }
    };
    let (known_by, warning) = tell(state, &hash, controls).await;
    Ok(Stored {
        asset_id: map.asset_id,
        privacy: controls.privacy_name(),
        scope: controls.scope_name(),
        already_stored: false,
        original_size: map.original_size,
        shard_count: map.shard_count,
        shard_hashes: map.shard_hashes,
        registered_block,
        placements,
        distributed,
        known_by,
        warning,
    })
}

/// Tell the linked peers of a public asset. Returns how many know of it, and why others may not
/// find it. Of a private one only those hear whom it is shared with.
async fn tell(state: &DaemonState, hash: &[u8; 32], controls: Controls) -> (usize, Option<String>) {
    let network = state.network.as_ref();
    let for_all = !controls.is_private() && controls.scope == BlockchainScope::Network;
    let Some(network) = network.filter(|_| for_all) else {
        return (0, None);
    };
    let known_by = network.tell_of(&state.blockchain, hash).await;
    // An anonymous node tells nobody, as it was asked to.
    let nobody = known_by == 0 && !network.is_anonymous().await;
    let nobody = nobody.then(|| {
        "no other node knows of it yet. Leave this one running: it tells the next one it links to"
            .to_string()
    });
    (known_by, peers_that_list_no_more(state).or(nobody))
}

/// Peers without room for some of our assets may have none for the next one. They count bytes, so a
/// small one may still fit.
fn peers_that_list_no_more(state: &DaemonState) -> Option<String> {
    let unlisted = state.network.as_ref()?.unlisted();
    let last = unlisted.last()?;
    Some(format!(
        "{} linked peer(s) no longer list all of your assets, and those who ask them may not find \
         this one. The last said: {}. `hypermesh status` names them",
        unlisted.len(),
        last.why
    ))
}

/// Keep the shards on disk, and the key of a private asset sealed beside them.
fn save(
    state: &DaemonState,
    processed: &ProcessedAsset,
    name: &str,
    controls: Controls,
) -> anyhow::Result<ShardMap> {
    let key = &processed.decryption_key;
    let envelope = controls.is_private().then(|| state.keys().seal(key));
    let files = state.shard_files();
    files.save(processed, envelope.transpose()?, name)
}

/// Where the chain says the asset is.
fn pointer(
    map: &ShardMap,
    controls: Controls,
    hashes: &[ContentHash],
    placements: &[ShardPlacement],
) -> StoragePointer {
    match controls.scope {
        // Never shown to peers, and no shard of it is handed out.
        BlockchainScope::Device => StoragePointer::Local {
            path: format!("shard_maps/{}.json", map.asset_id),
        },
        BlockchainScope::Network => StoragePointer::Sharded {
            shard_hashes: hashes.iter().map(|hash| hash.0).collect(),
            placements: placements.iter().map(|p| p.position).collect(),
        },
    }
}

/// The controls this node recorded an asset of its own with, and the block.
pub(super) async fn recorded_controls(
    state: &DaemonState,
    hash: &[u8; 32],
) -> Option<(Controls, u64)> {
    let head = state.blockchain.asset_head(hash).await?;
    let entry = state.blockchain.entry_at(&head).await?;
    // A registration copied from the peer it was fetched from is not ours.
    (author(&entry) == state.node_id).then(|| (Controls::recorded(&entry), head.block_index))
}

/// The same content under the same controls is the same asset (R4). Under
/// others it would undo what was promised for the first.
async fn already_stored(
    state: &DaemonState,
    hash: &[u8; 32],
    wanted: Controls,
) -> Result<Option<Stored>, RpcError> {
    let Some((controls, registered_block)) = recorded_controls(state, hash).await else {
        return Ok(None);
    };
    let asset_id = hex::encode(hash);
    let Ok(map) = state.shard_files().load_map(&asset_id) else {
        return Ok(None); // Its files are gone: store it anew.
    };
    if controls != wanted {
        return Err(invalid(format!(
            "asset {asset_id} is already stored as {} with scope {}, which cannot be changed",
            controls.privacy_name(),
            controls.scope_name()
        )));
    }
    let (known_by, warning) = tell(state, hash, controls).await;
    Ok(Some(Stored {
        asset_id,
        privacy: controls.privacy_name(),
        scope: controls.scope_name(),
        already_stored: true,
        original_size: map.original_size,
        shard_count: map.shard_count,
        shard_hashes: map.shard_hashes,
        registered_block,
        placements: Vec::new(),
        distributed: Distributed::default(),
        known_by,
        warning,
    }))
}

async fn process(new: NewAsset, id: &[u8; 32]) -> anyhow::Result<ProcessedAsset> {
    let asset = Asset {
        id: hex::encode(id),
        metadata: PipelineInputMetadata {
            name: new.name,
            content_type: new.content_type.to_string(),
            size: new.data.len(),
            created_at: chrono::Utc::now().timestamp(),
            custom: HashMap::new(),
        },
        data: new.data,
    };
    AssetPipeline::default()?
        .process_asset_with_privacy(asset, new.controls.privacy)
        .await
        .context("the asset pipeline failed")
}

/// Which peer each shard goes to: PoS decides who may hold one, measured
/// proximity decides where. Nowhere without peers, or for a device asset.
async fn place(
    state: &DaemonState,
    processed: &ProcessedAsset,
    controls: Controls,
) -> (Vec<NetworkNode>, Vec<ShardPlacement>) {
    let network = state.network.as_ref();
    let Some(network) = network.filter(|_| controls.scope == BlockchainScope::Network) else {
        return Default::default();
    };
    let mut peers = network.get_connected_nodes().await;
    peers.retain(|peer| peer.connection.is_some());
    let shards = &processed.shards;
    let id = &processed.asset_id;
    let placements = place_shards(&peers, shards, &Held::new(), id, controls.privacy).await;
    (peers, placements)
}

/// Write the asset's entry on this node's chain and return its block.
async fn record(
    state: &DaemonState,
    hash: [u8; 32],
    category: AssetCategory,
    pointer: StoragePointer,
    controls: Controls,
) -> Result<u64, RpcError> {
    let proof = StateProof::generate_from_network(&state.node_id).await;
    let proof = proof.map_err(|e| internal(format!("no state proof: {e}")))?;
    let network_scope = if controls.is_private() {
        private_scope(&state.node_id)?
    } else {
        NetworkScope::Global
    };
    let data = AssetData {
        config: format!("STORE:SHARDED:{}", hex::encode(hash)).into_bytes(),
        definition: hash.to_vec(),
        metadata: Vec::new(),
    };
    let registration = AssetRegistration::from_asset_data(&data, network_scope, category);
    let entry = BlockAssetEntry::new_bound(hash, &proof, pointer, registration);
    let block = state.blockchain.add_block(vec![entry]).await;
    let block = block.map_err(|e| internal(format!("the chain refused the asset: {e}")))?;
    Ok(block.index)
}

/// The scope that marks an asset as private to this node.
fn private_scope(node_id: &str) -> Result<NetworkScope, RpcError> {
    let mut id = [0u8; 32];
    hex::decode_to_slice(node_id, &mut id)
        .map_err(|e| internal(format!("this node's id is not a key hash: {e}")))?;
    Ok(NetworkScope::Private(NodeFingerprint(id)))
}

/// Write down who keeps which shard. From then on `network::keeping` sees to it that somebody does.
fn note_holders(state: &DaemonState, map: &ShardMap, controls: Controls, placed: &[Placed]) {
    let mut holders = Holders::nobody(controls.is_private(), &map.shard_hashes);
    for placed in placed.iter().filter(|placed| placed.sent) {
        holders.shards[placed.shard].given_to(&placed.node_id);
    }
    if let Err(e) = state.shard_holders().save(&map.asset_id, &holders) {
        tracing::warn!(
            "Who keeps the shards of {} is not saved: {e:#}",
            map.asset_id
        );
    }
}

/// Send each shard to its peer, or to another.
async fn distribute(
    state: &DaemonState,
    asset: &ProcessedAsset,
    controls: Controls,
    placements: Vec<ShardPlacement>,
    peers: Vec<NetworkNode>,
) -> (Vec<Placed>, Distributed) {
    let Some(transport) = &state.shard_transport else {
        return Default::default();
    };
    let nothing_yet = Held::new();
    let result = distribute_to_peers(
        &asset.shards,
        &asset.asset_id,
        controls.privacy,
        placements,
        peers,
        &nothing_yet,
        transport.as_ref(),
    );
    let result = result.await;
    let placed = result.placed.into_iter().map(|(shard, (p, sent))| Placed {
        shard,
        node_id: p.node_id,
        coordinate: p.position,
        sent,
    });
    let placed: Vec<Placed> = placed.collect();
    let sent = placed.iter().filter(|p| p.sent).count();
    let name = |id: &str| hypermesh_lib::shorten(id, 8).to_string();
    let reasons = result.reasons.iter();
    let distributed = Distributed {
        sent,
        failed: placed.len() - sent,
        reasons: reasons
            .map(|(id, why)| format!("{}: {why}", name(id)))
            .collect(),
    };
    (placed, distributed)
}

pub(super) fn invalid(message: impl Into<String>) -> RpcError {
    rpc_err(INVALID_PARAMS, message.into())
}

pub(super) fn internal(e: impl std::fmt::Display) -> RpcError {
    rpc_err(INTERNAL_ERROR, format!("{e:#}"))
}

fn rpc_err(code: i64, message: String) -> RpcError {
    RpcError {
        code,
        message,
        data: None,
    }
}

#[cfg(test)]
#[path = "tests/put.rs"]
mod tests;
