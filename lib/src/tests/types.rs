// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

// --- NetworkId::from_wire_str (the ONE ingress boundary) ---

#[test]
fn network_id_from_wire_dns_hex_roundtrips() {
    // The DNS/domain form is hex(BLAKE3(domain)[..16]) — a 32-char lowercase
    // hex string. from_wire_str must hex-decode it so it round-trips through
    // Display and equals the domain's own derived id.
    let domain = "home.persist.hypermesh";
    let derived = {
        let h = blake3::hash(domain.as_bytes());
        let mut id = [0u8; 16];
        id.copy_from_slice(&h.as_bytes()[..16]);
        NetworkId(id)
    };
    let wire = derived.to_string(); // 32 lowercase hex chars
    assert_eq!(wire.len(), 32);
    assert_eq!(NetworkId::from_wire_str(&wire), derived);
    assert_eq!(NetworkId::from_wire_str(&wire).to_string(), wire);
}

#[test]
fn network_id_from_wire_free_form_is_deterministic() {
    // The CLI default "trustnet-test" is NOT 32-hex, so it folds via BLAKE3.
    // Deterministic + distinct from other labels; two nodes with the same
    // wire string map to the same NetworkId (so they still agree).
    let a = NetworkId::from_wire_str("trustnet-test");
    let b = NetworkId::from_wire_str("trustnet-test");
    assert_eq!(a, b);
    assert_ne!(a, NetworkId::from_wire_str("other-net"));
    // Never accidentally collides with the default sentinel.
    assert_ne!(a, DEFAULT_NETWORK);
}

// --- NodeId ---

#[test]
fn node_id_from_public_key() {
    let pubkey = b"test-falcon-1024-public-key-data";
    let id1 = NodeId::from_public_key(pubkey);
    let id2 = NodeId::from_public_key(pubkey);
    assert_eq!(id1, id2, "from_public_key must be deterministic");

    // Different key must produce different id
    let id3 = NodeId::from_public_key(b"different-key");
    assert_ne!(id1, id3);
}

#[test]
fn node_id_from_bytes_roundtrip() {
    let bytes = [0xAB; 32];
    let id = NodeId::from_bytes(bytes);
    assert_eq!(id.as_bytes(), &bytes);
}

#[test]
fn node_id_display() {
    let mut bytes = [0u8; 32];
    bytes[0] = 0xDE;
    bytes[1] = 0xAD;
    bytes[2] = 0xBE;
    bytes[3] = 0xEF;
    let id = NodeId::from_bytes(bytes);
    let display = format!("{}", id);
    assert_eq!(display, "deadbeef\u{2026}");
}

#[test]
fn node_id_to_hex() {
    let id = NodeId::from_bytes([0xFF; 32]);
    let hex = id.to_hex();
    assert_eq!(hex.len(), 64);
    assert!(hex.chars().all(|c| c == 'f'));
}

#[test]
fn node_id_zeroed() {
    let id = NodeId::zeroed();
    assert_eq!(id.as_bytes(), &[0u8; 32]);
}

#[test]
fn node_id_serde_roundtrip() {
    let id = NodeId::from_public_key(b"test-key");
    let json = serde_json::to_string(&id).expect("test: serialize");
    let back: NodeId = serde_json::from_str(&json).expect("test: deserialize");
    assert_eq!(id, back);
}

#[test]
fn node_id_copy_semantics() {
    let id = NodeId::from_bytes([1u8; 32]);
    let copied = id; // Copy
    assert_eq!(id, copied); // Original still usable
}

// --- ScopedIdentity ---

#[test]
fn scoped_identity_anonymous_device() {
    let scope = IdentityScope::anonymous_device();
    assert_eq!(scope.blockchain_scope, BlockchainScope::Device);
    assert!(!scope.tracked);
}

#[test]
fn scoped_identity_private_network() {
    let scope = IdentityScope::private_network();
    assert_eq!(scope.blockchain_scope, BlockchainScope::Network);
    assert!(scope.tracked);
}

#[test]
fn scoped_identity_public_network() {
    let scope = IdentityScope::public_network();
    assert_eq!(scope.blockchain_scope, BlockchainScope::Network);
    assert!(scope.tracked);
}

#[test]
fn scoped_identity_new_node() {
    let node_id = NodeId::from_public_key(b"test-key");
    let scope = IdentityScope::anonymous_device();
    let identity = ScopedIdentity::new_node(node_id, scope);
    assert_eq!(identity.node_id, node_id);
    assert_eq!(identity.workload_type, WorkloadType::Node);
    assert_eq!(identity.scope, scope);
    assert!(identity.label.is_none());
}

#[test]
fn scoped_identity_serde_roundtrip() {
    let node_id = NodeId::from_public_key(b"serde-test-key");
    let identity =
        ScopedIdentity::new_node_with_label(node_id, IdentityScope::private_network(), "my-node");
    let json = serde_json::to_string(&identity).expect("test: serialize");
    let back: ScopedIdentity = serde_json::from_str(&json).expect("test: deserialize");
    assert_eq!(identity.node_id, back.node_id);
    assert_eq!(identity.workload_type, back.workload_type);
    assert_eq!(identity.scope, back.scope);
    assert_eq!(identity.label, back.label);
}

#[test]
fn workload_type_display() {
    assert_eq!(WorkloadType::Node.to_string(), "Node");
    assert_eq!(WorkloadType::Service.to_string(), "Service");
    assert_eq!(WorkloadType::Agent.to_string(), "Agent");
}

#[test]
fn identity_scope_display() {
    let scope = IdentityScope::anonymous_device();
    assert_eq!(scope.to_string(), "Device:untracked");

    let scope = IdentityScope::private_network();
    assert_eq!(scope.to_string(), "Network:tracked");
}

#[test]
fn scoped_identity_display() {
    let node_id = NodeId::from_bytes([0xAB; 32]);
    let identity = ScopedIdentity::new_node(node_id, IdentityScope::anonymous_device());
    let display = format!("{}", identity);
    assert!(display.contains("Node"), "got: {display}");
    assert!(display.contains("abababab"), "got: {display}");
}

// --- ContentHash ---

#[test]
fn content_hash_roundtrip() {
    let bytes = [42u8; 32];
    let hash = ContentHash::from_bytes(bytes);
    assert_eq!(hash.as_bytes(), &bytes);
}

#[test]
fn content_hash_zeroed() {
    let hash = ContentHash::zeroed();
    assert_eq!(hash.as_bytes(), &[0u8; 32]);
}

#[test]
fn privacy_mode_presets() {
    assert_eq!(PrivacyMode::ANONYMOUS.scope, AccessScope::Unbounded);
    assert_eq!(PrivacyMode::PRIVATE.scope, AccessScope::Bounded);
    assert_eq!(PrivacyMode::PUBLIC.scope, AccessScope::Unbounded);

    let modes = [
        PrivacyMode::ANONYMOUS,
        PrivacyMode::PRIVATE,
        PrivacyMode::PUBLIC,
    ];
    assert_eq!(modes.map(|mode| mode.tracked), [false, true, true]);
}

#[test]
fn privacy_mode_caesar_multiplier() {
    assert!((PrivacyMode::ANONYMOUS.caesar_multiplier() - 0.0).abs() < f64::EPSILON);
    assert!((PrivacyMode::PRIVATE.caesar_multiplier() - 0.5).abs() < f64::EPSILON);
    assert!((PrivacyMode::PUBLIC.caesar_multiplier() - 1.0).abs() < f64::EPSILON);
}

#[test]
fn privacy_mode_serde_roundtrip() {
    let modes = [
        PrivacyMode::ANONYMOUS,
        PrivacyMode::PRIVATE,
        PrivacyMode::PUBLIC,
    ];
    for mode in &modes {
        let json = serde_json::to_string(mode).expect("test: serialize");
        let back: PrivacyMode = serde_json::from_str(&json).expect("test: deserialize");
        assert_eq!(*mode, back);
    }
}

#[test]
fn asset_address_roundtrip() {
    let hash = ContentHash::from_bytes([0xAB; 32]);
    let addr = AssetAddress::new(10, -20, 30, &hash).expect("test: valid address");
    assert_eq!(addr.matrix_coords(), (10, -20, 30));
    assert_eq!(addr.shard_index(), 0);
    assert!(addr.is_hypermesh());
}

#[test]
fn asset_address_shard_derivation() {
    let hash = ContentHash::from_bytes([0xCD; 32]);
    let parent = AssetAddress::new(0, 0, 0, &hash).expect("test: valid address");
    let shard3 = parent.shard(3).expect("test: valid shard");
    assert_eq!(shard3.shard_index(), 3);
    assert_eq!(shard3.parent(), parent);
}

#[test]
fn asset_address_ipv6_roundtrip() {
    let hash = ContentHash::from_bytes([0x11; 32]);
    let addr = AssetAddress::new(1, 2, 3, &hash).expect("test: valid address");
    let ipv6 = addr.to_ipv6();
    let back = AssetAddress::from_ipv6(ipv6).expect("test: valid ipv6");
    assert_eq!(addr, back);
}

#[test]
fn blockchain_scope_display() {
    assert_eq!(BlockchainScope::Device.to_string(), "Device");
    assert_eq!(BlockchainScope::Network.to_string(), "Network");
}

#[test]
fn pipeline_stage_display() {
    assert_eq!(PipelineStage::Compress.to_string(), "Compress");
    assert_eq!(PipelineStage::Encrypt.to_string(), "Encrypt");
    assert_eq!(PipelineStage::Shard.to_string(), "Shard");
    assert_eq!(PipelineStage::Distribute.to_string(), "Distribute");
}

#[test]
fn network_genesis_and_membership_commitments() {
    const GENESIS: &str = "984599365ca0a3afbbd4629389e7e1411834194170223d9fba69b41ef820a9a9";
    const MEMBER: &str = "6ad9bef473a72fa49e843070d778b99547c2bf404c5c2bade2747bd97e8d02a1";
    let device = ContentHash([7; 32]);
    let g1 = NetworkGenesis {
        network_id: NetworkId([1; 16]),
        founder: NodeId([1; 32]),
        founder_device_genesis: ContentHash([2; 32]),
        created_epoch: 10,
    };
    let mut g2 = g1;
    g2.network_id.0[0] = 2;
    let join = |g: &NetworkGenesis| NetworkMembership {
        network_genesis: g.commitment(),
        member: NodeId([3; 32]),
        member_device_genesis: device,
        admitted_epoch: 11,
    };
    let (m1, m2) = (join(&g1), join(&g2));
    assert!(m1 != m2 && [m1, m2].iter().all(|m| m.member_device_genesis == device));
    let subs: [fn(&mut NetworkGenesis, &mut NetworkMembership); 4] = [
        |g, m| (g.network_id.0[0], m.network_genesis[0]) = (9, 9),
        |g, m| (g.founder.0[0], m.member.0[0]) = (9, 9),
        |g, m| (g.founder_device_genesis.0[0], m.member_device_genesis.0[0]) = (9, 9),
        |g, m| (g.created_epoch, m.admitted_epoch) = (0, 0),
    ];
    for substitute in subs {
        let (mut g, mut m) = (g1, m1);
        substitute(&mut g, &mut m);
        assert!(g.commitment() != g1.commitment() && m.commitment() != m1.commitment());
    }
    assert_eq!(hex::encode(g1.commitment()), GENESIS);
    assert_eq!(hex::encode(m1.commitment()), MEMBER);
}
