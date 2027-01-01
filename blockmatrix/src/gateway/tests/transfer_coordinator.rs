// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::super::transfer_protocol::TransferRollback;
use super::*;
use async_trait::async_trait;
use hypermesh_lib::ContentHash;
use std::sync::Mutex as StdMutex;

/// In-process mock transport that captures sent messages and lets a
/// test register a programmable target responder.
pub struct MockTransport {
    pub locks: Arc<StdMutex<Vec<TransferLockMessage>>>,
    pub releases: Arc<StdMutex<Vec<TransferRelease>>>,
    pub rollbacks: Arc<StdMutex<Vec<TransferRollback>>>,
    responder: Arc<StdMutex<Option<Responder>>>,
}

type Responder = Box<dyn Fn(TransferRegisterRequest) -> RegisterReply + Send>;

pub enum RegisterReply {
    Ack(Box<TransferRegisterAck>),
    Reject(String),
    Silent, // simulate timeout — never returns
}

impl MockTransport {
    pub fn new() -> Self {
        Self {
            locks: Arc::new(StdMutex::new(Vec::new())),
            releases: Arc::new(StdMutex::new(Vec::new())),
            rollbacks: Arc::new(StdMutex::new(Vec::new())),
            responder: Arc::new(StdMutex::new(None)),
        }
    }

    pub fn set_responder<F>(&self, f: F)
    where
        F: Fn(TransferRegisterRequest) -> RegisterReply + Send + 'static,
    {
        *self.responder.lock().expect("test: responder lock") = Some(Box::new(f));
    }
}

#[async_trait]
impl TransferTransport for MockTransport {
    async fn broadcast_lock(&self, msg: TransferLockMessage) -> Result<(), GatewayError> {
        self.locks.lock().expect("test: locks lock").push(msg);
        Ok(())
    }

    async fn send_register_request(
        &self,
        _peer: &PeerCertFingerprint,
        req: TransferRegisterRequest,
        _deadline: Duration,
    ) -> Result<TransferRegisterAck, GatewayError> {
        let reply = {
            let guard = self.responder.lock().expect("test: responder lock");
            match guard.as_ref() {
                Some(f) => f(req.clone()),
                None => RegisterReply::Ack(Box::new(TransferRegisterAck {
                    transfer_id: req.transfer_id.clone(),
                    target_block_hash: format!("tgt-{}", req.transfer_id),
                    state_proof: StateProof::new_for_testing(),
                    accepted: true,
                    reason: None,
                    acked_at: 0,
                })),
            }
        };
        match reply {
            RegisterReply::Ack(ack) => Ok(*ack),
            RegisterReply::Reject(detail) => Ok(TransferRegisterAck {
                transfer_id: req.transfer_id,
                target_block_hash: String::new(),
                state_proof: StateProof::default(),
                accepted: false,
                reason: Some(detail),
                acked_at: 0,
            }),
            RegisterReply::Silent => {
                tokio::time::sleep(Duration::from_secs(60)).await;
                Err(GatewayError::TransportFailure {
                    transfer_id: req.transfer_id,
                    detail: "silent (should have timed out)".into(),
                })
            }
        }
    }

    async fn broadcast_release(&self, msg: TransferRelease) -> Result<(), GatewayError> {
        self.releases.lock().expect("test: releases lock").push(msg);
        Ok(())
    }

    async fn broadcast_rollback(&self, msg: TransferRollback) -> Result<(), GatewayError> {
        self.rollbacks
            .lock()
            .expect("test: rollbacks lock")
            .push(msg);
        Ok(())
    }
}

fn make_blockchain() -> Arc<NodeBlockchain> {
    use crate::matrix::coordinate::MatrixCoordinate;
    let coord = MatrixCoordinate::new(0, 0, 0).expect("test: coord");
    Arc::new(NodeBlockchain::new(coord))
}

fn sample_manifest() -> Vec<ShardManifestEntry> {
    vec![ShardManifestEntry {
        shard_id: ContentHash([0xAB; 32]),
        size_bytes: 64,
        source_matrix: None,
    }]
}

#[tokio::test]
async fn test_coordinator_unfederated_peer_short_circuits() {
    let bc = make_blockchain();
    let transport = Arc::new(MockTransport::new());
    let coord = TransferCoordinator::new(
        bc.clone(),
        transport.clone(),
        Arc::new(DenyAllFederation),
        "src-chain".into(),
    );

    let err = coord
        .initiate(
            AssetId::from("asset-deny"),
            "tgt-chain".into(),
            "peer-fingerprint-x".into(),
            BlockchainScope::Network,
            sample_manifest(),
            StateProof::new_for_testing(),
        )
        .await
        .unwrap_err();

    assert!(matches!(err, GatewayError::FederationRejected { .. }));
    // No wire traffic, no chain growth.
    assert!(transport.locks.lock().expect("test: locks lock").is_empty());
}

#[tokio::test]
async fn test_coordinator_happy_path() {
    let bc = make_blockchain();
    let initial_height = bc.get_height().await;
    let transport = Arc::new(MockTransport::new());
    let coord = TransferCoordinator::new(
        bc.clone(),
        transport.clone(),
        Arc::new(AllowAllFederation),
        "src-chain".into(),
    );

    let outcome = coord
        .initiate(
            AssetId::from("asset-happy"),
            "tgt-chain".into(),
            "peer-fp-1".into(),
            BlockchainScope::Network,
            sample_manifest(),
            StateProof::new_for_testing(),
        )
        .await
        .expect("test: initiate");

    // Source chain should now have lock + release + receipt blocks.
    let new_height = bc.get_height().await;
    assert_eq!(new_height, initial_height + 3, "expected 3 new blocks");

    assert!(!outcome.source_block_hash.is_empty());
    assert!(outcome.target_block_hash.starts_with("tgt-"));

    let locks = transport.locks.lock().expect("test: locks lock").clone();
    assert_eq!(locks.len(), 1);
    let releases = transport
        .releases
        .lock()
        .expect("test: releases lock")
        .clone();
    assert_eq!(releases.len(), 1);

    let stored = coord
        .get_transfer(&outcome.transfer_id)
        .await
        .expect("test: tracked");
    assert_eq!(stored.state, CoordinatorState::Released);
}

#[tokio::test]
async fn test_coordinator_target_rejection() {
    let bc = make_blockchain();
    let transport = Arc::new(MockTransport::new());
    transport.set_responder(|_req| RegisterReply::Reject("hash mismatch".into()));

    let coord = TransferCoordinator::new(
        bc.clone(),
        transport.clone(),
        Arc::new(AllowAllFederation),
        "src-chain".into(),
    );

    let err = coord
        .initiate(
            AssetId::from("asset-reject"),
            "tgt-chain".into(),
            "peer-fp-2".into(),
            BlockchainScope::Network,
            sample_manifest(),
            StateProof::new_for_testing(),
        )
        .await
        .unwrap_err();

    assert!(matches!(err, GatewayError::TargetRejected { .. }));
    let rollbacks = transport
        .rollbacks
        .lock()
        .expect("test: rollbacks lock")
        .clone();
    assert_eq!(rollbacks.len(), 1);
    assert!(matches!(
        rollbacks[0].reason,
        RollbackReason::TargetRejected { .. }
    ));
}

#[tokio::test]
async fn test_coordinator_register_timeout() {
    let bc = make_blockchain();
    let transport = Arc::new(MockTransport::new());
    transport.set_responder(|_req| RegisterReply::Silent);

    let coord = TransferCoordinator::new(
        bc.clone(),
        transport.clone(),
        Arc::new(AllowAllFederation),
        "src-chain".into(),
    );
    coord.set_register_timeout(Duration::from_millis(150)).await;

    let err = coord
        .initiate(
            AssetId::from("asset-timeout"),
            "tgt-chain".into(),
            "peer-fp-3".into(),
            BlockchainScope::Network,
            sample_manifest(),
            StateProof::new_for_testing(),
        )
        .await
        .unwrap_err();

    assert!(matches!(err, GatewayError::RegisterTimeout { .. }));
    let rollbacks = transport
        .rollbacks
        .lock()
        .expect("test: rollbacks lock")
        .clone();
    assert_eq!(rollbacks.len(), 1);
    assert!(matches!(
        rollbacks[0].reason,
        RollbackReason::RegisterTimeout { .. }
    ));
}

#[tokio::test]
async fn test_handle_register_request_writes_target_chain() {
    let bc = make_blockchain();
    let initial_height = bc.get_height().await;
    let transport = Arc::new(MockTransport::new());
    let coord = TransferCoordinator::new(
        bc.clone(),
        transport,
        Arc::new(AllowAllFederation),
        "tgt-chain".into(),
    );

    let req = TransferRegisterRequest {
        transfer_id: "tx-tgt-1".into(),
        asset_id: AssetId::from("asset-tgt"),
        source_chain_id: "src-chain".into(),
        target_chain_id: "tgt-chain".into(),
        shard_manifest: sample_manifest(),
        lock_block_hash: "src-lock-hash".into(),
        lock_state_proof: StateProof::new_for_testing(),
        source_scope: BlockchainScope::Device,
        target_scope: BlockchainScope::Network,
        sent_at: 0,
    };

    let ack = coord
        .handle_register_request(req, StateProof::new_for_testing())
        .await
        .expect("test: handle register");

    assert!(ack.accepted, "ack must be accepted");
    assert!(!ack.target_block_hash.is_empty());

    // Target chain grew by registration + receipt = 2 blocks.
    let new_height = bc.get_height().await;
    assert_eq!(new_height, initial_height + 2);
}

#[tokio::test]
async fn test_resume_in_flight_empty_chain_returns_empty() {
    let bc = make_blockchain();
    let transport = Arc::new(MockTransport::new());
    let coord = TransferCoordinator::new(bc, transport, Arc::new(AllowAllFederation), "any".into());
    let resumed = coord
        .resume_in_flight()
        .await
        .expect("test: empty chain returns ok");
    assert!(resumed.is_empty());
}

/// Phase G.2: chain-scan recovery picks up locks without matching
/// release entries, ignores fully-completed transfers, and ignores
/// rollbacks (which are themselves release entries).
#[tokio::test]
async fn test_resume_in_flight_chain_scan_g2() {
    let bc = make_blockchain();
    let transport = Arc::new(MockTransport::new());
    let coord = TransferCoordinator::new(
        bc.clone(),
        transport,
        Arc::new(AllowAllFederation),
        "src-chain".into(),
    );
    let proof = StateProof::new_for_testing();

    // Seed three transfers:
    //   tx-complete: lock + release (should NOT be in resume list)
    //   tx-inflight: lock only      (SHOULD be in resume list)
    //   tx-rolled-back: lock + rollback-release (NOT in resume list)
    coord
        .write_lock_entry(
            "tx-complete",
            &AssetId::from("asset-complete"),
            BlockchainScope::Device,
            BlockchainScope::Network,
            &proof,
        )
        .await
        .expect("test: lock complete");
    coord
        .write_release_entry(
            "tx-complete",
            &AssetId::from("asset-complete"),
            "completed cross-network transfer",
            proof.clone(),
        )
        .await
        .expect("test: release complete");

    coord
        .write_lock_entry(
            "tx-inflight",
            &AssetId::from("asset-inflight"),
            BlockchainScope::Device,
            BlockchainScope::Network,
            &proof,
        )
        .await
        .expect("test: lock inflight");

    coord
        .write_lock_entry(
            "tx-rolled-back",
            &AssetId::from("asset-rolled"),
            BlockchainScope::Device,
            BlockchainScope::Network,
            &proof,
        )
        .await
        .expect("test: lock rolled");
    coord
        .write_release_entry(
            "tx-rolled-back",
            &AssetId::from("asset-rolled"),
            "TargetRejected: hash mismatch",
            proof.clone(),
        )
        .await
        .expect("test: release rolled");

    // Build a NEW coordinator on the same chain — simulates daemon
    // restart with persisted on-chain state but empty in-memory map.
    let transport2 = Arc::new(MockTransport::new());
    let coord2 = TransferCoordinator::new(
        bc,
        transport2,
        Arc::new(AllowAllFederation),
        "src-chain".into(),
    );

    let resumed = coord2
        .resume_in_flight()
        .await
        .expect("test: resume_in_flight scan");

    assert_eq!(
        resumed.len(),
        1,
        "expected exactly 1 in-flight transfer, got {:?}",
        resumed.iter().map(|t| &t.transfer_id).collect::<Vec<_>>()
    );
    assert_eq!(resumed[0].transfer_id, "tx-inflight");
    assert_eq!(resumed[0].state, CoordinatorState::Locked);
    assert!(resumed[0].source_lock_block_hash.is_some());
    assert!(resumed[0].source_release_block_hash.is_none());

    // The in-memory map was repopulated.
    let stored = coord2.get_transfer("tx-inflight").await;
    assert!(stored.is_some(), "in-memory map updated by resume scan");
}
