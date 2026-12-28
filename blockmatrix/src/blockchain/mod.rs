// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! BlockMatrix Storage & Indexing Engine (`node ≡ asset ≡ index`)
//!
//! In Hypermesh, **assets have blockchains, not nodes**. Nodes maintain **BlockMatrix indices**
//! that they cache, validate, and sign.
//!
//! Every sovereign asset (device identity, data container, compute job, DNS registration, or
//! Layer 5 CAESAR value packet) carries its own unbroken provenance hash chain
//! ([`AssetLineage`] / [`PresentedAssetChain`]).
//!
//! Key Architectural Invariants:
//! - **Assets Have Blockchains**: Each asset carries its own cryptographic lineage ("car-title model").
//! - **Nodes Have Indices**: A node is a physical/logical computing presence at matrix coordinate `(x, y, z)`
//!   with a FALCON-1024 identity. It caches, validates via Proof of State (Space, Time, Stake identity binding, Work),
//!   and signs asset entries into its local [`AssetChainIndex`] and [`ReceivedAssetStore`].
//! - **Genesis**: A node's genesis block registers a `BaseSystem(Blockchain)` marker asset; the node binary
//!   registers its hardware and Device Identity assets in block 1. Its local linear block storage log acts as a
//!   durability container.
//! - Genesis block includes the node's MatrixCoordinate
//! - Block propagation uses matrix topology for neighbor discovery
//! - **Zero Global Consensus**: State simply is what it is. Design target: cross-node asset movement presents the
//!   asset's lineage directly to the recipient, who validates the cryptographic trail internally and indexes it
//!   without spine grafting or network-wide consensus voting.

pub mod accept;
pub mod asset_index;
pub mod attestations;
pub mod block;
pub mod block_sink;
pub mod chain;
pub mod errors;
pub mod genesis_assessor;
pub mod genesis_auth;
pub mod genesis_crypto;
pub mod genesis_ops;
pub mod lineage;
pub mod mutations;
pub mod node_chain;
pub mod present;
pub mod propagation;
pub mod stoq_transport;
pub mod sync_manager;
pub mod sync_protocol;
pub mod validation;

pub use accept::{
    chain_footprint_bytes, entry_footprint_bytes, AcceptReceipt, AcceptReject, PresentedAssetChain,
    ReceivedAssetStore, StoreBound, MAX_RECEIVED_CHAINS, MAX_RECEIVED_CHAIN_ENTRIES,
    MAX_RECEIVED_STORE_BYTES,
};
pub use asset_index::{AssetChainIndex, AssetEntryLocator, AssetHighWater};
pub use attestations::{
    attestation_footprint_bytes, matrix_index_of, verify_attestation, MirrorAttestationPool,
    MirrorSealReceipt, PoolFull, MAX_ATTESTATIONS_PER_ASSET, MAX_ATTESTATION_POOL_BYTES,
    MAX_TOTAL_ATTESTATIONS,
};
pub use block::{Block, BlockHeader};
pub use block_sink::BlockSink;
pub use errors::{BlockchainError, PropagationError, Result, StateError};
pub use genesis_assessor::{
    GenesisAssessor, HardwareProbe, RealHardwareProbe, SyntheticHardwareProbe,
};
pub use genesis_auth::{GenesisAuthManager, GenesisCredentials};
pub use lineage::{AssetLineage, LineageBreak};
pub use node_chain::{ChainStats, NodeBlockchain};
pub use propagation::{
    BlockPropagator, BlockTransport, PropagationResult, PropagationStrategy, SimulatedTransport,
};
pub use stoq_transport::StoqBlockTransportAdapter;
pub use sync_manager::{
    BlockProvider, NetworkMembership, NodeBlockchainBlockProvider, SyncConfig, SyncManager,
    SyncMessage, SyncObserver, SyncState,
};
pub use validation::{ChainValidator, ValidationRules};
