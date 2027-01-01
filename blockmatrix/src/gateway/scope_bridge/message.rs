// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What crosses the bridge between two scopes.

use hypermesh_lib::{AssetId, BlockchainScope, ContentHash};

// ---------------------------------------------------------------------------
// Bridge message types
// ---------------------------------------------------------------------------

/// Messages exchanged between scopes during a transfer.
#[derive(Debug, Clone)]
pub enum BridgeMessage {
    /// Request to lock an asset on its current scope.
    LockRequest {
        asset_id: AssetId,
        transfer_id: String,
    },
    /// Confirmation that an asset is locked.
    LockConfirmed { transfer_id: String },
    /// Request to register an asset on the target scope.
    RegisterRequest {
        asset_id: AssetId,
        transfer_id: String,
        target_scope: BlockchainScope,
    },
    /// Confirmation that registration is complete.
    RegisterConfirmed { transfer_id: String },
    /// Request to release a lock (rollback).
    RollbackRequest { transfer_id: String, reason: String },
}

// ---------------------------------------------------------------------------
// ScopeBridge
// ---------------------------------------------------------------------------

/// A shard that must be moved between scopes during a transfer.
#[derive(Debug, Clone)]
pub struct TransferShard {
    /// Content hash identifying this shard.
    pub shard_id: ContentHash,
    /// Raw shard data.
    pub data: Vec<u8>,
}
