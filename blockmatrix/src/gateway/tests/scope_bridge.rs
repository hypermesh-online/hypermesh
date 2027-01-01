// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::super::asset_transfer::DefaultTransferValidator;
use super::*;
use crate::network::shard_transport::MockShardTransport;
use hypermesh_lib::ContentHash;

fn make_bridge() -> ScopeBridge {
    ScopeBridge::new(Arc::new(DefaultTransferValidator))
}

fn make_transfer(id: &str) -> AssetTransfer {
    AssetTransfer::new(
        id.to_string(),
        AssetId::from("asset-xyz"),
        BlockchainScope::Device,
        BlockchainScope::Network,
    )
}

#[tokio::test]
async fn test_bridge_happy_path() {
    let bridge = make_bridge();
    let transfer = make_transfer("tx-100");
    bridge.register_transfer(transfer).await;

    let status = bridge
        .bridge_transfer("tx-100")
        .await
        .expect("test: bridge transfer");
    assert_eq!(status, TransferStatus::Confirmed);

    // Verify final state
    let all = bridge.list_transfers().await;
    let t = all
        .iter()
        .find(|t| t.transfer_id == "tx-100")
        .expect("test: find transfer");
    assert_eq!(t.status, TransferStatus::Confirmed);
    assert!(t.source_proofs_verified);
    assert!(t.target_proofs_verified);
}

#[tokio::test]
async fn test_bridge_transfer_not_found() {
    let bridge = make_bridge();
    let err = bridge.bridge_transfer("nonexistent").await.unwrap_err();
    assert!(matches!(err, GatewayError::TransferNotFound { .. }));
}

#[tokio::test]
async fn test_sync_asset_state_active() {
    let bridge = make_bridge();
    let transfer = make_transfer("tx-200");
    bridge.register_transfer(transfer).await;

    let state = bridge
        .sync_asset_state(&AssetId::from("asset-xyz"))
        .await
        .expect("test: sync state");
    assert_eq!(state, Some(TransferStatus::Pending));
}

#[tokio::test]
async fn test_sync_asset_state_none() {
    let bridge = make_bridge();
    let state = bridge
        .sync_asset_state(&AssetId::from("no-such-asset"))
        .await
        .expect("test: sync state");
    assert!(state.is_none());
}

#[tokio::test]
async fn test_route_rollback_message() {
    let bridge = make_bridge();
    let transfer = make_transfer("tx-300");
    bridge.register_transfer(transfer).await;

    // Lock first so rollback (fail + rollback) can proceed
    bridge.lock_on_source("tx-300").await.expect("test: lock");

    let msg = BridgeMessage::RollbackRequest {
        transfer_id: "tx-300".to_string(),
        reason: "user cancelled".to_string(),
    };
    bridge
        .route_message(msg, BlockchainScope::Device)
        .await
        .expect("test: route rollback");

    let all = bridge.list_transfers().await;
    let t = all
        .iter()
        .find(|t| t.transfer_id == "tx-300")
        .expect("test: find transfer");
    assert_eq!(t.status, TransferStatus::RolledBack);
}

#[tokio::test]
async fn test_bridge_with_transport_sends_shards() {
    let mock_transport = Arc::new(MockShardTransport::new());
    let target_node = NodeId::from_bytes([0xAA; 32]);

    let bridge = ScopeBridge::with_transport(
        Arc::new(DefaultTransferValidator),
        mock_transport.clone(),
        target_node,
    );

    let transfer = make_transfer("tx-transport-1");
    bridge.register_transfer(transfer).await;

    // Attach shards to the transfer
    let shards = vec![
        TransferShard {
            shard_id: ContentHash([0x01; 32]),
            data: vec![0xDE, 0xAD],
        },
        TransferShard {
            shard_id: ContentHash([0x02; 32]),
            data: vec![0xBE, 0xEF],
        },
    ];
    bridge
        .attach_shards("tx-transport-1", shards)
        .await
        .expect("test: attach shards");

    // Run the full bridge transfer
    let status = bridge
        .bridge_transfer("tx-transport-1")
        .await
        .expect("test: bridge transfer with transport");
    assert_eq!(status, TransferStatus::Confirmed);

    // Verify shards were sent via the mock transport
    assert_eq!(mock_transport.shard_count().await, 2);

    let fetched = mock_transport
        .fetch_shard(&target_node, &ContentHash([0x01; 32]))
        .await
        .expect("test: fetch shard 1");
    assert_eq!(fetched, vec![0xDE, 0xAD]);

    let fetched2 = mock_transport
        .fetch_shard(&target_node, &ContentHash([0x02; 32]))
        .await
        .expect("test: fetch shard 2");
    assert_eq!(fetched2, vec![0xBE, 0xEF]);
}

#[tokio::test]
async fn test_bridge_transport_failure_during_transit() {
    let mock_transport = Arc::new(MockShardTransport::new());
    let target_node = NodeId::from_bytes([0xBB; 32]);

    // Mark the target unreachable so sends fail
    mock_transport.set_unreachable(&target_node).await;

    let bridge = ScopeBridge::with_transport(
        Arc::new(DefaultTransferValidator),
        mock_transport.clone(),
        target_node,
    );

    let transfer = make_transfer("tx-fail-transport");
    bridge.register_transfer(transfer).await;

    // Attach a shard that will fail to send
    let shards = vec![TransferShard {
        shard_id: ContentHash([0x03; 32]),
        data: vec![0xFF],
    }];
    bridge
        .attach_shards("tx-fail-transport", shards)
        .await
        .expect("test: attach shards");

    // The bridge_transfer should fail because transit sends fail
    // The transfer advances to InTransit state then the send fails,
    // but begin_transit already changed state. The error propagates up.
    let result = bridge.bridge_transfer("tx-fail-transport").await;
    assert!(result.is_err(), "Expected transport failure to propagate");

    // No shards should have been stored
    assert_eq!(mock_transport.shard_count().await, 0);
}

// --- Blockchain-write tests ---

fn make_blockchain() -> Arc<crate::blockchain::NodeBlockchain> {
    use crate::matrix::coordinate::MatrixCoordinate;
    let coord = MatrixCoordinate::new(7, 7, 7).expect("test: valid coord");
    Arc::new(crate::blockchain::NodeBlockchain::new(coord))
}

fn make_bridge_with_blockchain(bc: Arc<crate::blockchain::NodeBlockchain>) -> ScopeBridge {
    ScopeBridge::with_blockchain(Arc::new(DefaultTransferValidator), bc)
}

#[tokio::test]
async fn test_scope_bridge_writes_lock_to_blockchain() {
    let bc = make_blockchain();
    let initial_height = bc.get_height().await;

    let bridge = make_bridge_with_blockchain(bc.clone());
    let transfer = make_transfer("tx-bc-lock");
    bridge.register_transfer(transfer).await;

    // Execute lock
    bridge
        .lock_on_source("tx-bc-lock")
        .await
        .expect("test: lock");

    // Verify blockchain grew by one block (the TransferLockEntry)
    let new_height = bc.get_height().await;
    assert_eq!(
        new_height,
        initial_height + 1,
        "Lock should write one block to blockchain"
    );

    // Verify the block contains a Local storage pointer with the lock JSON
    let block = bc
        .get_block(new_height)
        .await
        .expect("test: get lock block");
    assert_eq!(block.entries.len(), 1);
    if let StoragePointer::Local { ref path } = block.entries[0].storage_pointer {
        assert!(
            path.contains("tx-bc-lock"),
            "Lock entry should reference the transfer ID"
        );
        assert!(
            path.contains("transfer_id"),
            "Lock entry should be serialized JSON"
        );
    } else {
        unreachable!("Expected StoragePointer::Local for lock entry");
    }
}

#[tokio::test]
async fn test_scope_bridge_writes_registration_on_confirm() {
    let bc = make_blockchain();
    let bridge = make_bridge_with_blockchain(bc.clone());
    let transfer = make_transfer("tx-bc-confirm");
    bridge.register_transfer(transfer).await;

    // Drive through full lifecycle
    let status = bridge
        .bridge_transfer("tx-bc-confirm")
        .await
        .expect("test: bridge transfer");
    assert_eq!(status, TransferStatus::Confirmed);

    // Lock writes 1 block, confirm writes 1 block = 2 new blocks
    // (begin_transit does not write a block)
    let height = bc.get_height().await;
    assert!(
        height >= 2,
        "Expected at least 2 blocks (lock + registration), got {}",
        height
    );

    // Last block should be the registration entry
    let last_block = bc
        .get_block(height)
        .await
        .expect("test: get registration block");
    if let StoragePointer::Local { ref path } = last_block.entries[0].storage_pointer {
        assert!(
            path.contains("tx-bc-confirm"),
            "Registration entry should reference the transfer ID"
        );
        assert!(
            path.contains("registered_at"),
            "Registration entry should contain registered_at field"
        );
    } else {
        unreachable!("Expected StoragePointer::Local for registration entry");
    }
}

#[tokio::test]
async fn test_scope_bridge_writes_release_on_failure() {
    let bc = make_blockchain();
    let bridge = make_bridge_with_blockchain(bc.clone());
    let transfer = make_transfer("tx-bc-fail");
    bridge.register_transfer(transfer).await;

    // Lock, then fail
    bridge
        .lock_on_source("tx-bc-fail")
        .await
        .expect("test: lock");
    let height_after_lock = bc.get_height().await;

    bridge
        .fail_transfer("tx-bc-fail", "test failure".to_string())
        .await
        .expect("test: fail");

    // Fail should write 1 more block (release entry)
    let height_after_fail = bc.get_height().await;
    assert_eq!(
        height_after_fail,
        height_after_lock + 1,
        "Fail should write one release block"
    );

    let release_block = bc
        .get_block(height_after_fail)
        .await
        .expect("test: get release block");
    if let StoragePointer::Local { ref path } = release_block.entries[0].storage_pointer {
        assert!(
            path.contains("tx-bc-fail"),
            "Release entry should reference the transfer ID"
        );
        assert!(
            path.contains("test failure"),
            "Release entry should contain the failure reason"
        );
    } else {
        unreachable!("Expected StoragePointer::Local for release entry");
    }
}

#[tokio::test]
async fn test_scope_bridge_no_blockchain_still_works() {
    // Verify that the original behavior (no blockchain) is unchanged.
    let bridge = make_bridge();
    let transfer = make_transfer("tx-no-bc");
    bridge.register_transfer(transfer).await;

    let status = bridge
        .bridge_transfer("tx-no-bc")
        .await
        .expect("test: bridge transfer without blockchain");
    assert_eq!(status, TransferStatus::Confirmed);
}
