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
pub mod state;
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
pub use state::{BlockQuery, ChainSnapshot, ChainStateManager, SortOrder, StorageStats};
pub use stoq_transport::StoqBlockTransportAdapter;
pub use sync_manager::{
    BlockProvider, NetworkMembership, NodeBlockchainBlockProvider, SyncConfig, SyncManager,
    SyncMessage, SyncObserver, SyncState,
};
pub use validation::{ChainValidator, ValidationRules};

use crate::matrix::coordinate::MatrixCoordinate;
use std::path::Path;

/// Create a new node blockchain with all components initialized
pub async fn create_node_blockchain(
    node_coordinate: MatrixCoordinate,
    storage_path: impl AsRef<Path>,
) -> std::result::Result<(NodeBlockchain, ChainStateManager, BlockPropagator), String> {
    // Create the blockchain
    let blockchain = NodeBlockchain::new(node_coordinate);

    // Create state manager
    let state_manager = ChainStateManager::new(node_coordinate, storage_path);
    state_manager.initialize().await?;

    // Create propagator with default broadcast strategy
    let propagator = BlockPropagator::new(node_coordinate, PropagationStrategy::Broadcast);

    Ok((blockchain, state_manager, propagator))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[tokio::test]
    async fn test_full_blockchain_creation() {
        let temp_dir = TempDir::new().expect("test: create temp dir");
        let coord = MatrixCoordinate::new(1, 2, 3).expect("test: create coordinate");

        let result = create_node_blockchain(coord, temp_dir.path()).await;

        assert!(result.is_ok());
        let (blockchain, _state_manager, _propagator) = result.expect("test: create blockchain");

        // Verify components are initialized
        assert_eq!(blockchain.node_coordinate(), &coord);
        assert_eq!(blockchain.get_height().await, 0); // Genesis only

        // Verify state manager created directories
        assert!(temp_dir.path().join("blocks").exists());
        assert!(temp_dir.path().join("snapshots").exists());
    }
}
