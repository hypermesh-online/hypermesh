// Copyright (C) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use hypermesh_lib::ContentHash;
use hypermesh_lib::NetworkId;
use hypermesh_lib::PrivacyMode;

#[test]
fn test_hypermesh_ebpf_creation() {
    let ebpf = HyperMeshEbpf::new(EbpfConfig::default());
    assert!(ebpf.is_ok());

    let ebpf = ebpf.expect("test: create HyperMeshEbpf");
    let caps = ebpf.capabilities();
    assert!(!caps.kernel_version.is_empty());
}

#[test]
fn test_default_creation() {
    let ebpf = HyperMeshEbpf::default();
    assert!(!ebpf.capabilities().kernel_version.is_empty());
}

#[test]
fn test_metrics_collection() {
    let ebpf = HyperMeshEbpf::default();
    let metrics = ebpf.collect_metrics();
    assert_eq!(metrics.pos_metrics.total_validations, 0);
    assert_eq!(metrics.transport_metrics.total_packets, 0);
}

#[test]
fn test_set_privacy_tier() {
    let ebpf = HyperMeshEbpf::default();
    let network = NetworkId([1u8; 16]);
    let result = ebpf.set_privacy_tier(network, PrivacyMode::PUBLIC);
    assert!(result.is_ok());
}

#[test]
fn test_set_routing_rule() {
    let ebpf = HyperMeshEbpf::default();
    let dest = MatrixPosition {
        x: 1.0,
        y: 2.0,
        z: 3.0,
    };
    let next_hop = MatrixPosition {
        x: 4.0,
        y: 5.0,
        z: 6.0,
    };
    let result = ebpf.set_routing_rule(dest, next_hop);
    assert!(result.is_ok());
}

#[test]
fn test_register_asset_hash() {
    let ebpf = HyperMeshEbpf::default();
    let hash = ContentHash::from_bytes([42u8; 32]);
    let metadata = ShardMetadata {
        shard_index: 0,
        shard_count: 10,
        position: MatrixPosition {
            x: 1.0,
            y: 2.0,
            z: 3.0,
        },
    };
    let result = ebpf.register_asset_hash(hash, metadata);
    assert!(result.is_ok());
}

// -------------------------------------------------------------------
// State storage and retrieval tests
// -------------------------------------------------------------------

#[test]
fn test_routing_rule_stores_and_retrieves() {
    let ebpf = HyperMeshEbpf::default();
    let dest = MatrixPosition {
        x: 10.0,
        y: 20.0,
        z: 30.0,
    };
    let next_hop = MatrixPosition {
        x: 11.0,
        y: 21.0,
        z: 31.0,
    };

    assert_eq!(ebpf.routing_rule_count(), 0);

    ebpf.set_routing_rule(dest, next_hop)
        .expect("test: set routing rule");

    assert_eq!(ebpf.routing_rule_count(), 1);

    let retrieved = ebpf.get_routing_rule(&dest);
    assert!(retrieved.is_some(), "routing rule should be retrievable");

    let hop = retrieved.expect("test: unwrap routing rule");
    assert_eq!(hop.x, 11.0);
    assert_eq!(hop.y, 21.0);
    assert_eq!(hop.z, 31.0);

    // Non-existent destination returns None
    let missing = MatrixPosition {
        x: 99.0,
        y: 99.0,
        z: 99.0,
    };
    assert!(ebpf.get_routing_rule(&missing).is_none());
}

#[test]
fn test_routing_rule_overwrites() {
    let ebpf = HyperMeshEbpf::default();
    let dest = MatrixPosition {
        x: 1.0,
        y: 2.0,
        z: 3.0,
    };
    let hop_a = MatrixPosition {
        x: 4.0,
        y: 5.0,
        z: 6.0,
    };
    let hop_b = MatrixPosition {
        x: 7.0,
        y: 8.0,
        z: 9.0,
    };

    ebpf.set_routing_rule(dest, hop_a)
        .expect("test: set first rule");
    ebpf.set_routing_rule(dest, hop_b)
        .expect("test: set second rule");

    assert_eq!(ebpf.routing_rule_count(), 1);
    let hop = ebpf
        .get_routing_rule(&dest)
        .expect("test: get overwritten rule");
    assert_eq!(hop.x, 7.0);
}

#[test]
fn test_asset_hash_stores_and_retrieves() {
    let ebpf = HyperMeshEbpf::default();
    let hash = ContentHash::from_bytes([0xABu8; 32]);
    let metadata = ShardMetadata {
        shard_index: 3,
        shard_count: 14,
        position: MatrixPosition {
            x: 5.0,
            y: 6.0,
            z: 7.0,
        },
    };

    assert_eq!(ebpf.asset_hash_count(), 0);

    ebpf.register_asset_hash(hash, metadata)
        .expect("test: register asset hash");

    assert_eq!(ebpf.asset_hash_count(), 1);

    let retrieved = ebpf.get_asset_hash(&hash);
    assert!(retrieved.is_some(), "asset hash should be retrievable");

    let meta = retrieved.expect("test: unwrap asset hash metadata");
    assert_eq!(meta.shard_index, 3);
    assert_eq!(meta.shard_count, 14);
    assert_eq!(meta.position.x, 5.0);

    // Non-existent hash returns None
    let missing = ContentHash::from_bytes([0xFFu8; 32]);
    assert!(ebpf.get_asset_hash(&missing).is_none());
}

#[test]
fn test_pos_validation_stores_and_retrieves() {
    let ebpf = HyperMeshEbpf::default();
    let hash_valid = ContentHash::from_bytes([0x01u8; 32]);
    let hash_invalid = ContentHash::from_bytes([0x02u8; 32]);

    assert_eq!(ebpf.pos_validation_count(), 0);

    ebpf.set_pos_validation(hash_valid, true)
        .expect("test: set valid pos");
    ebpf.set_pos_validation(hash_invalid, false)
        .expect("test: set invalid pos");

    assert_eq!(ebpf.pos_validation_count(), 2);

    assert_eq!(ebpf.get_pos_validation(&hash_valid), Some(true));
    assert_eq!(ebpf.get_pos_validation(&hash_invalid), Some(false));

    // Non-existent returns None
    let missing = ContentHash::from_bytes([0xFFu8; 32]);
    assert_eq!(ebpf.get_pos_validation(&missing), None);
}

#[test]
fn test_pos_validation_overwrite() {
    let ebpf = HyperMeshEbpf::default();
    let hash = ContentHash::from_bytes([0x10u8; 32]);

    ebpf.set_pos_validation(hash, true)
        .expect("test: set valid");
    assert_eq!(ebpf.get_pos_validation(&hash), Some(true));

    // Overwrite with false
    ebpf.set_pos_validation(hash, false)
        .expect("test: set invalid");
    assert_eq!(ebpf.get_pos_validation(&hash), Some(false));
    assert_eq!(ebpf.pos_validation_count(), 1);
}

// -------------------------------------------------------------------
// NIC capabilities and offload policy tests
// -------------------------------------------------------------------

#[test]
fn test_detect_nic_capabilities() {
    let mut ebpf = HyperMeshEbpf::default();
    assert!(ebpf.capabilities().nic_capabilities.is_none());

    let nic = ebpf.detect_nic_capabilities("lo");
    assert_eq!(nic.interface, "lo");
    assert!(!nic.supports_xdp_offload);

    // Should be cached in capabilities now
    assert!(ebpf.capabilities().nic_capabilities.is_some());
}

#[test]
fn test_set_offload_policy_without_xdp() {
    // set_offload_policy is a no-op if no XDP manager is attached
    let mut ebpf = HyperMeshEbpf::default();
    ebpf.set_offload_policy(OffloadPolicy::Required);
    // Should not panic or error
}

// -------------------------------------------------------------------
// KernelPosConfig orchestrator tests
// -------------------------------------------------------------------

#[test]
fn test_set_kernel_pos_config_no_xdp() {
    // Without an XDP manager, set_kernel_pos_config should succeed
    let mut ebpf = HyperMeshEbpf::default();
    let cfg = KernelPosConfig::default();
    let result = ebpf.set_kernel_pos_config(&cfg);
    assert!(result.is_ok());
}

#[test]
fn test_set_kernel_pos_config_custom_values() {
    let mut ebpf = HyperMeshEbpf::default();
    let cfg = KernelPosConfig {
        max_timestamp_skew_ns: 10 * 60 * 1_000_000_000,
        validation_ttl_ns: 30 * 60 * 1_000_000_000,
        enabled: false,
    };
    let result = ebpf.set_kernel_pos_config(&cfg);
    assert!(result.is_ok());
}

// -------------------------------------------------------------------
// P5 map-population wiring tests (userspace-verifiable, no kernel).
//
// Without an attached XDP program these are graceful no-ops returning
// Ok — proving the userspace-only tier is unaffected (graceful
// degradation). The kernel DROP == userspace-reject behaviour is
// deferred to P8 (real load on trust.hypermesh.online).
// -------------------------------------------------------------------

#[test]
fn test_set_peer_pos_validated_no_xdp_is_noop() {
    let ebpf = HyperMeshEbpf::default();
    let src_ip = [0x20u8; 16]; // IPv6 global unicast prefix
                               // valid=true, algorithm=FALCON — no XDP attached → graceful Ok.
    assert!(ebpf
        .set_peer_pos_validated(src_ip, true, ALG_FALCON_1024)
        .is_ok());
    // Removing a peer (valid=false) is likewise a graceful no-op.
    assert!(ebpf
        .set_peer_pos_validated(src_ip, false, ALG_FALCON_1024)
        .is_ok());
}

#[test]
fn test_set_matrix_route_active_no_xdp_is_noop() {
    let ebpf = HyperMeshEbpf::default();
    let dest = MatrixPosition {
        x: 3.0,
        y: 4.0,
        z: 5.0,
    };
    assert!(ebpf.set_matrix_route_active(dest, 2, true).is_ok());
    assert!(ebpf.set_matrix_route_active(dest, 2, false).is_ok());
}

#[test]
fn test_matrix_position_wire_bytes_layout() {
    // The routing_map key is the raw 12-byte (3x f32 LE) position,
    // exactly as carried in the on-wire MATRIX extension header.
    let pos = MatrixPosition {
        x: 1.5,
        y: -2.0,
        z: 3.25,
    };
    let bytes = matrix_position_to_wire_bytes(&pos);
    assert_eq!(bytes.len(), 12);
    assert_eq!(
        f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        1.5
    );
    assert_eq!(
        f32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        -2.0
    );
    assert_eq!(
        f32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
        3.25
    );
}

#[test]
fn test_register_asset_hash_no_xdp_still_stores_userspace() {
    // register_asset_hash pushes to the kernel asset_hash_map when the
    // XDP program is attached, but MUST still populate the userspace
    // HashMap when it is not (graceful degradation).
    let ebpf = HyperMeshEbpf::default();
    let hash = ContentHash::from_bytes([0x77u8; 32]);
    let metadata = ShardMetadata {
        shard_index: 2,
        shard_count: 14,
        position: MatrixPosition {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
    };
    assert!(ebpf.register_asset_hash(hash, metadata).is_ok());
    assert_eq!(ebpf.asset_hash_count(), 1);
    assert!(ebpf.get_asset_hash(&hash).is_some());
}

#[test]
fn test_attach_xdp_reuses_existing_manager() {
    let mut ebpf = HyperMeshEbpf::default();
    let xdp = XdpManager::new(ebpf.policy_manager.clone()).expect("xdp");
    let mut att = XdpKernelAttachment::default();
    att.interface.push_str("eth0");
    let slot = Arc::clone(&xdp.kernel_attachment);
    *slot.write() = Some(att.clone());
    ebpf.xdp_manager = Some(xdp);
    assert!(ebpf.attach_xdp("lo").is_ok());
    assert!(Arc::ptr_eq(
        &slot,
        &ebpf.xdp_ref().expect("xdp").kernel_attachment
    ));
    assert_eq!(ebpf.xdp_kernel_attachment(), Some(att));
}

// -------------------------------------------------------------------
// DEFERRED TO P8 (kernel runtime verification on trust.hypermesh.online)
// -------------------------------------------------------------------

/// P8 checklist — verify the kernel DROP mirrors the userspace reject.
///
/// This CANNOT run here: loading/attaching an XDP program needs root +
/// a writable bpffs, and injecting crafted IPv6/QUIC frames to observe
/// XDP_DROP needs a real (or veth) NIC. On the remote:
///
///   1. `mount -t bpf bpf /sys/fs/bpf` (if not already mounted).
///   2. Ship `target/bpf/hypermesh_xdp.o` alongside the binary (the
///      musl deploy build must include it; `attach()` looks in
///      `/sys/fs/bpf/hypermesh_xdp` then `target/bpf/hypermesh_xdp.o`).
///   3. Run the node as root (or with CAP_BPF+CAP_NET_ADMIN) so
///      `XdpManager::attach()` succeeds instead of falling back.
///   4. Authenticate a peer; confirm `pos_header_map[src].validated=1`
///      and `policy_map[src].requires_pos=1` (`bpftool map dump`).
///   5. Inject a HyperMesh QUIC frame from an UNvalidated source →
///      expect `stats_map.packets_dropped` to increment (XDP_DROP),
///      matching the userspace `validate_packet` → Drop decision.
///   6. Register an asset; confirm `asset_hash_map[hash].registered=1`
///      and that a frame referencing an unregistered asset is dropped.
///   7. Activate a `routing_map` entry; confirm a matrix-routed frame
///      returns XDP_TX (packets_redirected increments).
#[test]
#[ignore = "P8: requires root + bpffs + real NIC to load/attach XDP and observe kernel DROP; verified on trust.hypermesh.online, not in this sandbox"]
fn p8_kernel_drop_equals_userspace_reject() {
    // Intentionally empty — the assertion is the checklist above,
    // executed manually/scripted on the remote in P8.
}
