// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use stoq::TransportConfig;

#[test]
fn test_matrix_message_serialization() {
    let coord = MatrixCoordinate::new(10, 20, 30).expect("test: valid coordinate");

    let announcement = MatrixNodeAnnouncement {
        coordinate: coord,
        node_id: "test_node".to_string(),
        privacy_mode: "Public".to_string(),
        protocol_version: MATRIX_PROTOCOL_VERSION.to_string(),
        pos_token: None,
        services: vec!["matrix".to_string()],
    };

    let message = MatrixMessage::Announcement(announcement);

    // Serialize
    let json = serde_json::to_string(&message).expect("test: serialization");

    // Deserialize
    let deserialized: MatrixMessage = serde_json::from_str(&json).expect("test: deserialization");

    match deserialized {
        MatrixMessage::Announcement(ann) => {
            assert_eq!(ann.coordinate, coord);
            assert_eq!(ann.node_id, "test_node");
        }
        _ => panic!("Wrong message type"),
    }
}

#[test]
fn test_neighbor_discovery_message() {
    let coord = MatrixCoordinate::new(5, 10, 15).expect("test: valid coordinate");

    let request = NeighborDiscoveryRequest {
        from_coordinate: coord,
        max_distance: 100.0,
        max_neighbors: 10,
    };

    let message = MatrixMessage::DiscoveryRequest(request);
    let json = serde_json::to_string(&message).expect("test: serialization");

    // Should deserialize correctly
    let _deserialized: MatrixMessage = serde_json::from_str(&json).expect("test: deserialization");
}

#[test]
fn test_announce_reflector_status_serialization() {
    // Build a minimal MatrixStoqIntegration-like scenario by
    // directly testing the announcement message format.
    let msg = MatrixMessage::ReflectorHeartbeat {
        network_id: "test-network".to_string(),
        block_height: 42,
        health_score: 1.0,
    };
    let bytes = serde_json::to_vec(&msg).expect("test: serialize");
    assert!(!bytes.is_empty());

    let parsed: MatrixMessage = serde_json::from_slice(&bytes).expect("test: deserialize");
    assert!(matches!(
        parsed,
        MatrixMessage::ReflectorHeartbeat { network_id, block_height: 42, health_score }
            if network_id == "test-network" && (health_score - 1.0).abs() < f64::EPSILON
    ));
}

#[tokio::test]
async fn test_stoq_integration_creation() {
    let coord = MatrixCoordinate::new(0, 0, 0).expect("test: valid coordinate");
    let config = TransportConfig {
        port: 0, // Use OS-assigned port to avoid conflicts
        bind_address: std::net::Ipv6Addr::LOCALHOST,
        ..TransportConfig::default()
    };
    let transport = match StoqTransport::new(config).await {
        Ok(t) => Arc::new(t),
        Err(_) => return, // Skip if socket binding fails in CI
    };

    let integration = MatrixStoqIntegration::new(
        coord,
        "test_node".to_string(),
        transport,
        PrivacyMode::PRIVATE,
    )
    .await
    .expect("test: expected success");

    assert_eq!(integration.local_coordinate, coord);
    assert_eq!(integration.node_id, "test_node");
}

#[test]
fn test_key_share_distribute_serialization() {
    let msg = MatrixMessage::KeyShareDistribute {
        share_index: 3,
        share_data: vec![1, 2, 3, 4],
        fingerprint: [0xAA; 32],
    };
    let bytes = serde_json::to_vec(&msg).expect("test: serialize");
    let decoded: MatrixMessage = serde_json::from_slice(&bytes).expect("test: deserialize");
    match decoded {
        MatrixMessage::KeyShareDistribute {
            share_index,
            share_data,
            fingerprint,
        } => {
            assert_eq!(share_index, 3);
            assert_eq!(share_data, vec![1, 2, 3, 4]);
            assert_eq!(fingerprint, [0xAA; 32]);
        }
        _ => unreachable!("Expected KeyShareDistribute variant"),
    }
}

#[test]
fn test_threshold_sign_request_serialization() {
    let msg = MatrixMessage::ThresholdSignRequest {
        request_id: "req-001".to_string(),
        message_hash: [0xBB; 32],
        message: vec![10, 20, 30],
        ca_fingerprint: [0xCC; 32],
    };
    let bytes = serde_json::to_vec(&msg).expect("test: serialize");
    let decoded: MatrixMessage = serde_json::from_slice(&bytes).expect("test: deserialize");
    match decoded {
        MatrixMessage::ThresholdSignRequest {
            request_id,
            message_hash,
            message,
            ca_fingerprint,
        } => {
            assert_eq!(request_id, "req-001");
            assert_eq!(message_hash, [0xBB; 32]);
            assert_eq!(message, vec![10, 20, 30]);
            assert_eq!(ca_fingerprint, [0xCC; 32]);
        }
        _ => unreachable!("Expected ThresholdSignRequest variant"),
    }
}

#[test]
fn test_threshold_sign_response_serialization() {
    let msg = MatrixMessage::ThresholdSignResponse {
        request_id: "req-001".to_string(),
        share_data: vec![99, 100, 101],
        accepted: true,
    };
    let bytes = serde_json::to_vec(&msg).expect("test: serialize");
    let decoded: MatrixMessage = serde_json::from_slice(&bytes).expect("test: deserialize");
    match decoded {
        MatrixMessage::ThresholdSignResponse {
            request_id,
            share_data,
            accepted,
        } => {
            assert_eq!(request_id, "req-001");
            assert_eq!(share_data, vec![99, 100, 101]);
            assert!(accepted);
        }
        _ => unreachable!("Expected ThresholdSignResponse variant"),
    }
}

#[test]
fn test_key_rotation_message_serialization() {
    let msg = MatrixMessage::KeyRotation {
        old_key_fingerprint: "abcd1234".to_string(),
        new_key_fingerprint: "efgh5678".to_string(),
        reason: "Scheduled".to_string(),
        rotation_proof: vec![1, 2, 3, 4, 5],
        block_index: 42,
        timestamp: 1700000000,
    };
    let bytes = serde_json::to_vec(&msg).expect("test: serialize");
    let decoded: MatrixMessage = serde_json::from_slice(&bytes).expect("test: deserialize");
    match decoded {
        MatrixMessage::KeyRotation {
            old_key_fingerprint,
            new_key_fingerprint,
            reason,
            rotation_proof,
            block_index,
            timestamp,
        } => {
            assert_eq!(old_key_fingerprint, "abcd1234");
            assert_eq!(new_key_fingerprint, "efgh5678");
            assert_eq!(reason, "Scheduled");
            assert_eq!(rotation_proof, vec![1, 2, 3, 4, 5]);
            assert_eq!(block_index, 42);
            assert_eq!(timestamp, 1700000000);
        }
        _ => unreachable!("Expected KeyRotation variant"),
    }
}

#[test]
fn test_threshold_sign_response_rejected() {
    let msg = MatrixMessage::ThresholdSignResponse {
        request_id: "req-002".to_string(),
        share_data: Vec::new(),
        accepted: false,
    };
    let bytes = serde_json::to_vec(&msg).expect("test: serialize");
    let decoded: MatrixMessage = serde_json::from_slice(&bytes).expect("test: deserialize");
    match decoded {
        MatrixMessage::ThresholdSignResponse {
            request_id,
            accepted,
            share_data,
        } => {
            assert_eq!(request_id, "req-002");
            assert!(!accepted);
            assert!(share_data.is_empty());
        }
        _ => unreachable!("Expected ThresholdSignResponse variant"),
    }
}
