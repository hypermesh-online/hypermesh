// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Core chain data structures and read-only operations.
//!
//! `NodeBlockchain` holds the in-memory chain state (blocks, indices,
//! statistics) and exposes query methods.  Mutation methods live in
//! [`super::mutations`]; genesis-auth helpers in [`super::genesis_ops`].

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::RwLock;
use tracing::{debug, error, info, warn};

use super::asset_index::AssetChainIndex;
use super::attestations::MirrorAttestationPool;
use super::block::{Block, BlockHeader};
use super::genesis_auth::GenesisAuthManager;
use super::validation::ChainValidator;
use crate::matrix::coordinate::MatrixCoordinate;
use crate::proof_of_state::validation_service::ValidationService;
use crate::proof_of_state::StateRequirements;

mod headers;
mod lookup;
mod rebuild;

/// Statistics about a node's local BlockMatrix storage log and index.
#[derive(Debug, Clone, Default)]
pub struct ChainStats {
    /// Total number of blocks
    pub total_blocks: u64,
    /// Current chain height (latest block index)
    pub chain_height: u64,
    /// Total data size in bytes
    pub total_data_size: usize,
}

/// A node's local BlockMatrix storage container and asset index (`node ≡ asset ≡ index`).
///
/// In HyperMesh, assets have blockchains ([`super::lineage::AssetLineage`]), while nodes
/// maintain BlockMatrix indices that they cache, validate, and sign.
///
/// The node's linear block storage spine serves as an append-only durability log
/// (`BlockSink`) and batch storage container. Per-asset authority resides strictly
/// in the asset's self-contained provenance chain, addressed by `lineage_id`.
pub struct NodeBlockchain {
    /// The node's position in the matrix
    pub(crate) node_coordinate: MatrixCoordinate,

    /// The chain of blocks (index -> block)
    pub(crate) blocks: Arc<RwLock<HashMap<u64, Block>>>,

    /// Quick lookup: hash -> block index
    pub(crate) hash_index: Arc<RwLock<HashMap<String, u64>>>,

    /// Current chain head (latest block)
    pub(crate) head: Arc<RwLock<Option<Block>>>,

    /// Chain validator (structural: hash linkage, size)
    pub(crate) validator: ChainValidator,

    /// State proof validation service (four-proof: WHO/WHEN/WHERE/WHAT)
    pub(crate) state_proof_validator: Arc<ValidationService>,

    /// Chain statistics
    pub(crate) stats: Arc<RwLock<ChainStats>>,

    /// Genesis authentication manager (optional MFA)
    pub(crate) genesis_auth: Arc<RwLock<Option<GenesisAuthManager>>>,

    /// Block headers for lightweight chain verification.
    /// Stores headers for blocks we don't have full data for.
    pub(crate) headers: Arc<RwLock<HashMap<u64, BlockHeader>>>,

    /// Orphan buffer: received blocks whose predecessor is not (yet) known.
    ///
    /// Zero-trust (P1/F7): a received block is NEVER spliced into the chain
    /// on a missing or non-matching predecessor. Instead it waits here, keyed
    /// by its own `previous_hash`, until a verified predecessor with that hash
    /// is inserted — at which point the orphan is drained and linked.
    ///
    /// P6 (task #22.2): the buffer is BOUNDED. Each entry carries its arrival
    /// [`Instant`]; on insert we first evict entries older than
    /// [`ORPHAN_TTL`], then — if still at [`MAX_ORPHANS`] — evict the oldest
    /// remaining entry. Without this an authenticated peer could flood
    /// distinct-`previous_hash` orphans (each a fresh key) and grow this map
    /// without limit. Eviction only ever drops UNLINKED orphans; the
    /// buffer-then-link drain and its `content_binding_ok` re-verification are
    /// untouched (P1 invariant preserved).
    pub(crate) orphans: Arc<RwLock<HashMap<String, (Block, Instant)>>>,

    /// H3: node signer used to attach a FALCON-1024 `signed_proof` envelope to
    /// every entry of a LOCALLY-produced block (`add_block`).
    ///
    /// Threaded in by the live daemon (via [`with_signer`](Self::with_signer))
    /// so produced blocks carry a verifiable, identity-bound envelope to peers.
    /// `None` for dev/test/library chains that never publish to the network —
    /// they produce unsigned entries, which is fine because such chains are not
    /// the untrusted-remote accept path. The remote path
    /// (`insert_received_block`) verifies whatever envelope the producer
    /// attached; it does not use this signer.
    pub(crate) signer: Option<Arc<dyn hypermesh_lib::NodeSigner + Send + Sync>>,

    /// S3.0/B1: durable write-through sink for accepted blocks.
    ///
    /// When present (live daemon), EVERY block that reaches
    /// [`insert_block`](Self::insert_block) — from `add_block`,
    /// `insert_received_block`, or an orphan drain — is written to the WAL and
    /// block storage BEFORE it becomes visible in memory. Fail-closed: a
    /// persistence error aborts the insert, so the in-memory chain can never
    /// hold a block that a restart would lose.
    ///
    /// `None` for library/test chains: behaviour is exactly as it was before
    /// S3.0 (memory only).
    pub(crate) block_sink: Option<Arc<dyn super::block_sink::BlockSink>>,

    /// S3.0 QA follow-up (FIX 2): head reservation for local appends.
    ///
    /// [`add_block`](super::mutations) reads the head to derive the next index,
    /// then builds, signs and inserts the block. Without a reservation, every
    /// concurrent caller reads the SAME head, computes the SAME index, and all
    /// but one loses at the duplicate-index check inside
    /// [`insert_block`](Self::insert_block) — its already-built, already-signed
    /// block is thrown away. S3.0's durable write-through widened that window
    /// by exactly the fsync duration (measured: 2 of 8 concurrent writers
    /// survived).
    ///
    /// Holding this mutex across read-head → build → sign → insert serialises
    /// local appends, which is what an append to a single linear chain is
    /// anyway: index N+1 cannot be computed until N exists.
    ///
    /// LOCK ORDER: this is acquired BEFORE any of `blocks`/`headers`/
    /// `hash_index`/`head`/`stats` and is never taken while one of them is
    /// held; `insert_block` acquires those itself, so the reservation holder
    /// must not (and does not) hold them across the call.
    pub(crate) append_lock: Arc<tokio::sync::Mutex<()>>,

    /// S3.1: derived per-asset view of `blocks` — see
    /// [`AssetChainIndex`](super::asset_index::AssetChainIndex).
    ///
    /// Holds no authority and no data that is not already in the blocks; it
    /// exists so per-asset questions ("which asset authorizes this shard?",
    /// "what is this asset's history?") stop being full-chain linear scans.
    /// Rebuilt from the block set on load (`from_genesis`/`from_blocks`),
    /// maintained incrementally at the single insert chokepoint
    /// [`insert_block`](Self::insert_block), and undone on block removal
    /// ([`prune_to_headers`](Self::prune_to_headers)) so it can never point at
    /// a block the chain no longer holds.
    ///
    /// LOCK ORDER: this is acquired LAST, after every other chain lock —
    /// `append_lock → blocks → headers → hash_index → head → stats →
    /// asset_index`. It is never held while acquiring any of them, so it adds
    /// no cycle to the S3.0 order.
    pub(crate) asset_index: Arc<RwLock<AssetChainIndex>>,

    /// S3.3: OFF-SPINE mirror attestations, keyed by matrix position — see
    /// [`MirrorAttestationPool`](super::attestations::MirrorAttestationPool).
    ///
    /// Deliberately NOT part of the spine and NOT derived from the block set:
    /// attestations are third-party statements by mirrors, accumulated here
    /// until an OWNER seals them into a checkpoint entry
    /// ([`seal_mirror_attestations`](Self::seal_mirror_attestations)).
    /// Recording one consumes no `prev_asset_entry` / `asset_seq` slot, so N
    /// mirrors can attest concurrently without forking or renumbering the
    /// title.
    ///
    /// LOCK ORDER: acquired LAST, after `asset_index` —
    /// `append_lock → blocks → headers → hash_index → head → stats →
    /// asset_index → mirror_attestations`. It is never held while acquiring
    /// any of them (the seal path snapshots it, drops the guard, and only then
    /// calls `add_block`), so it adds no cycle to the S3.0 order.
    pub(crate) mirror_attestations: Arc<RwLock<MirrorAttestationPool>>,

    /// S3.4: adopted RECEIVED asset-chains, held aside from the node's own
    /// block chain — see [`ReceivedAssetStore`](super::accept::ReceivedAssetStore).
    ///
    /// A received asset's history is a run of entries from somebody else's
    /// container. It cannot join `blocks` (its blocks have their indices, their
    /// predecessors and their genesis, none of which are ours), and the
    /// block-accept path correctly refuses it. It lives here instead, verified
    /// against its own internal lineage and every signer, and queryable without
    /// any of it being able to move `head`, `blocks`, `stats` or `asset_index`.
    ///
    /// LOCK ORDER: acquired LAST, after `mirror_attestations` —
    /// `append_lock → blocks → headers → hash_index → head → stats →
    /// asset_index → mirror_attestations → received_chains`. The accept path
    /// releases every other lock before taking it (it reads
    /// `has_ever_seen_asset` first, then writes here), so it adds no cycle.
    pub(crate) received_chains: Arc<RwLock<super::accept::ReceivedAssetStore>>,
}

/// Maximum number of buffered orphan blocks (P6 task #22.2). Beyond this the
/// oldest orphan is evicted on each new insert — bounds a distinct-prev-hash
/// flood from an authenticated peer.
pub(crate) const MAX_ORPHANS: usize = 1024;

/// Time-to-live for a buffered orphan (P6 task #22.2). An orphan whose
/// predecessor never arrives is reclaimed after this window instead of
/// lingering forever.
pub(crate) const ORPHAN_TTL: std::time::Duration = std::time::Duration::from_secs(120);

impl NodeBlockchain {
    /// Create a new blockchain for a node.
    pub fn new(node_coordinate: MatrixCoordinate) -> Self {
        Self::from_genesis(node_coordinate, Block::genesis(node_coordinate))
    }

    /// Create a new blockchain seeded with an externally-constructed genesis.
    ///
    /// The genesis PATH is deterministic since S3.0/B2 — it is a pure function
    /// of (device assessment, coordinate, genesis epoch). But
    /// [`Block::genesis`] reads a fresh `GenesisEpoch::now()` on every call, so
    /// two calls a nanosecond apart still yield different blocks. When a caller
    /// persists the genesis to disk AND holds a blockchain in memory, both must
    /// reference the *same* block — otherwise block 1's `previous_hash` (taken
    /// from the in-memory head) won't match the on-disk genesis on restart.
    /// Use [`Block::genesis_with_identity_at`] / [`Block::genesis_from_assessment`]
    /// when the epoch must be pinned (network genesis, reproducibility tests).
    pub fn from_genesis(node_coordinate: MatrixCoordinate, genesis: Block) -> Self {
        Self::from_genesis_with_service(node_coordinate, genesis, ValidationService::new())
    }

    /// Shared body for [`from_genesis`](Self::from_genesis): seed the chain
    /// with an externally-built genesis and the supplied state-proof validator.
    fn from_genesis_with_service(
        node_coordinate: MatrixCoordinate,
        genesis: Block,
        state_proof_validator: ValidationService,
    ) -> Self {
        assert!(
            genesis.is_genesis(),
            "from_genesis requires a genesis block (index 0, zero previous_hash)"
        );

        let mut blocks = HashMap::new();
        let mut hash_index = HashMap::new();

        hash_index.insert(genesis.hash.clone(), genesis.index);
        blocks.insert(genesis.index, genesis.clone());

        let stats = ChainStats {
            total_blocks: 1,
            chain_height: 0,
            total_data_size: genesis.size(),
        };

        info!(
            "Created new blockchain for node at ({}, {}, {})",
            node_coordinate.x, node_coordinate.y, node_coordinate.z
        );

        // S3.1: seed the derived per-asset index from the genesis block.
        let asset_index = AssetChainIndex::rebuild([&genesis]);

        NodeBlockchain {
            node_coordinate,
            blocks: Arc::new(RwLock::new(blocks)),
            hash_index: Arc::new(RwLock::new(hash_index)),
            head: Arc::new(RwLock::new(Some(genesis))),
            validator: ChainValidator::new(),
            state_proof_validator: Arc::new(state_proof_validator),
            stats: Arc::new(RwLock::new(stats)),
            genesis_auth: Arc::new(RwLock::new(None)),
            headers: Arc::new(RwLock::new(HashMap::new())),
            orphans: Arc::new(RwLock::new(HashMap::new())),
            signer: None,
            block_sink: None,
            append_lock: Arc::new(tokio::sync::Mutex::new(())),
            asset_index: Arc::new(RwLock::new(asset_index)),
            mirror_attestations: Arc::new(RwLock::new(MirrorAttestationPool::new())),
            received_chains: Arc::new(RwLock::new(super::accept::ReceivedAssetStore::new())),
        }
    }

    /// H3: attach a node signer so locally-produced blocks (`add_block`) carry
    /// a FALCON-1024 `signed_proof` envelope bound to this node's identity.
    ///
    /// Builder form — the live daemon calls this right after constructing the
    /// chain (`from_genesis`/`from_blocks`) with its `FalconIdentity`. Chains
    /// without a signer produce unsigned entries.
    pub fn with_signer(mut self, signer: Arc<dyn hypermesh_lib::NodeSigner + Send + Sync>) -> Self {
        self.signer = Some(signer);
        self
    }

    /// S3.0/B1: attach a durable [`BlockSink`](super::block_sink::BlockSink) so
    /// every accepted block is written through to the WAL + block storage
    /// before it becomes visible in memory.
    ///
    /// Builder form, mirroring [`with_signer`](Self::with_signer) — the live
    /// daemon calls this right after constructing the chain
    /// (`from_genesis`/`from_blocks`) with its `PersistenceManager`. Chains
    /// without a sink keep the pre-S3.0 memory-only behaviour, which is
    /// correct for library and test chains that have no storage directory.
    pub fn with_persistence(mut self, sink: Arc<dyn super::block_sink::BlockSink>) -> Self {
        self.block_sink = Some(sink);
        self
    }

    /// Create a new blockchain with custom state proof requirements.
    ///
    /// Use `StateRequirements::production()` for production deployments,
    /// `StateRequirements::default()` for development/testing.
    pub fn with_requirements(
        node_coordinate: MatrixCoordinate,
        requirements: StateRequirements,
    ) -> Self {
        let mut chain = Self::new(node_coordinate);
        chain.state_proof_validator = Arc::new(ValidationService::with_requirements(requirements));
        chain
    }

    /// Get the node's matrix coordinate.
    pub fn node_coordinate(&self) -> &MatrixCoordinate {
        &self.node_coordinate
    }

    /// Number of blocks currently buffered as orphans (P6 task #22.2).
    ///
    /// Used to assert the orphan buffer stays bounded under a
    /// distinct-`previous_hash` flood.
    pub async fn orphan_count(&self) -> usize {
        self.orphans.read().await.len()
    }

    /// Get a block by index.
    pub async fn get_block(&self, index: u64) -> Option<Block> {
        self.blocks.read().await.get(&index).cloned()
    }

    /// Get a block by hash.
    pub async fn get_block_by_hash(&self, hash: &str) -> Option<Block> {
        let hash_index = self.hash_index.read().await;
        if let Some(&index) = hash_index.get(hash) {
            drop(hash_index);
            self.get_block(index).await
        } else {
            None
        }
    }

    /// Get the current chain head (latest block).
    pub async fn get_head(&self) -> Option<Block> {
        self.head.read().await.clone()
    }

    /// Get the chain height (index of latest block).
    pub async fn get_height(&self) -> u64 {
        self.head
            .read()
            .await
            .as_ref()
            .map(|b| b.index)
            .unwrap_or(0)
    }

    /// Get all blocks in order.
    pub async fn get_chain(&self) -> Vec<Block> {
        let blocks = self.blocks.read().await;
        let mut chain: Vec<Block> = blocks.values().cloned().collect();
        chain.sort_by_key(|b| b.index);
        chain
    }

    /// Validate the entire chain.
    pub async fn validate_chain(&self) -> bool {
        let chain = self.get_chain().await;

        if chain.is_empty() {
            warn!("Empty chain");
            return false;
        }

        if !chain[0].is_genesis() {
            error!("First block is not genesis");
            return false;
        }

        for i in 1..chain.len() {
            if !self
                .validator
                .validate_block(&chain[i], Some(&chain[i - 1]))
            {
                error!("Block {} failed validation", chain[i].index);
                return false;
            }
        }

        debug!("Chain validation successful for {} blocks", chain.len());
        true
    }

    /// Get chain statistics.
    pub async fn get_stats(&self) -> ChainStats {
        self.stats.read().await.clone()
    }

    /// Check if a block exists in this chain.
    pub async fn has_block(&self, hash: &str) -> bool {
        self.hash_index.read().await.contains_key(hash)
    }

    /// Get the last N blocks.
    pub async fn get_recent_blocks(&self, count: usize) -> Vec<Block> {
        let chain = self.get_chain().await;
        let start = chain.len().saturating_sub(count);
        chain[start..].to_vec()
    }

    /// Calculate chain's total size in bytes.
    pub async fn get_total_size(&self) -> usize {
        self.blocks.read().await.values().map(|b| b.size()).sum()
    }

    /// Insert a block into the chain (internal helper).
    ///
    /// S3.0/B1: this is the single insert chokepoint for `add_block`,
    /// `insert_received_block` and the orphan drain, so it is also where the
    /// durable write-through happens. The block is persisted BEFORE it is
    /// published to the in-memory maps, and a persistence failure aborts the
    /// insert (fail-closed) — memory never gets ahead of disk.
    pub(crate) async fn insert_block(&self, block: Block) -> Result<(), String> {
        let mut blocks = self.blocks.write().await;
        let mut hash_index = self.hash_index.write().await;
        let mut head = self.head.write().await;
        let mut stats = self.stats.write().await;
        // S3.1: acquired last, per the documented lock order, and held for the
        // whole publish so no reader can observe a block that the derived
        // per-asset index does not yet cover.
        let mut asset_index = self.asset_index.write().await;

        if blocks.contains_key(&block.index) {
            return Err(format!("Block {} already exists", block.index));
        }

        // Durable write-through (fail-closed). The write locks are held across
        // this await deliberately: no reader may observe a block that is not
        // yet on disk, and no concurrent insert may claim the same index while
        // this one is being written.
        if let Some(sink) = self.block_sink.as_ref() {
            sink.persist_block(&block).await.map_err(|e| {
                error!(
                    "Refusing block {} — durable persistence failed: {e}",
                    block.index,
                );
                format!("Block {} persistence failed: {e}", block.index)
            })?;
        }

        blocks.insert(block.index, block.clone());
        hash_index.insert(block.hash.clone(), block.index);
        // S3.1: the single insert chokepoint is also the single index
        // maintenance point — `add_block`, `insert_received_block` and the
        // orphan drain all reach the index through here.
        asset_index.index_block(&block);

        if head.as_ref().is_none_or(|h| block.index > h.index) {
            *head = Some(block.clone());
            stats.chain_height = block.index;
        }

        stats.total_blocks += 1;
        stats.total_data_size += block.size();

        Ok(())
    }
}

#[cfg(test)]
#[path = "tests/chain.rs"]
mod tests;
