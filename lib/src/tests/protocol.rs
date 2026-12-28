// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

// --- ErasureCodingParams ---

#[test]
fn erasure_coding_default() {
    let params = ErasureCodingParams::default();
    assert_eq!(params.data_shards, 10);
    assert_eq!(params.parity_shards, 4);
    assert_eq!(params.total_shards(), 14);
    assert!(params.validate().is_ok());
}

#[test]
fn erasure_coding_new_valid() {
    let params = ErasureCodingParams::new(20, 8).expect("test: valid params");
    assert_eq!(params.data_shards, 20);
    assert_eq!(params.parity_shards, 8);
    assert_eq!(params.total_shards(), 28);
}

#[test]
fn erasure_coding_zero_data_shards() {
    let result = ErasureCodingParams::new(0, 4);
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(err.to_string().contains("data_shards"));
}

#[test]
fn erasure_coding_zero_parity_shards() {
    let result = ErasureCodingParams::new(10, 0);
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(err.to_string().contains("parity_shards"));
}

#[test]
fn erasure_coding_exceeds_rs_limit() {
    let result = ErasureCodingParams::new(200, 100);
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(err.to_string().contains("256"));
}

#[test]
fn erasure_coding_at_rs_limit() {
    let params = ErasureCodingParams::new(200, 56).expect("test: at limit");
    assert_eq!(params.total_shards(), 256);
}

#[test]
fn erasure_coding_for_asset_size() {
    let small = ErasureCodingParams::for_asset_size(500_000);
    assert_eq!(small.data_shards, 4);
    assert_eq!(small.parity_shards, 2);

    let medium = ErasureCodingParams::for_asset_size(50_000_000);
    assert_eq!(medium.data_shards, 10);
    assert_eq!(medium.parity_shards, 4);

    let large = ErasureCodingParams::for_asset_size(500_000_000);
    assert_eq!(large.data_shards, 20);
    assert_eq!(large.parity_shards, 8);

    let vlarge = ErasureCodingParams::for_asset_size(5_000_000_000);
    assert_eq!(vlarge.data_shards, 40);
    assert_eq!(vlarge.parity_shards, 16);

    let massive = ErasureCodingParams::for_asset_size(50_000_000_000);
    assert_eq!(massive.data_shards, 80);
    assert_eq!(massive.parity_shards, 32);
}

#[test]
fn a_shard_count_tells_the_parameters() {
    for bytes in [1, 50_000_000, 500_000_000, 5_000_000_000, 50_000_000_000] {
        let params = ErasureCodingParams::for_asset_size(bytes);
        let total = usize::from(params.total_shards());
        let found = ErasureCodingParams::for_total_shards(total);
        assert_eq!(found, Some(params));
    }
    assert_eq!(ErasureCodingParams::for_total_shards(7), None);
}

#[test]
fn erasure_coding_display() {
    let params = ErasureCodingParams::default();
    assert_eq!(params.to_string(), "RS(10-of-14)");
}

#[test]
fn erasure_coding_serde_roundtrip() {
    let params = ErasureCodingParams::new(20, 8).expect("test: valid params");
    let json = serde_json::to_string(&params).expect("test: serialize");
    let back: ErasureCodingParams = serde_json::from_str(&json).expect("test: deserialize");
    assert_eq!(params, back);
}

// --- HardwareCapabilities ---

fn sample_hardware() -> HardwareCapabilities {
    HardwareCapabilities {
        cpu_cores: 4,
        cpu_clock_mhz: 2400,
        ram_bytes: 8_000_000_000,
        storage_bytes: 100_000_000_000,
        network_bandwidth_bps: 10_000_000,
        gpu_available: false,
        gpu_vram_bytes: None,
    }
}

#[test]
fn hardware_meets_minimum_spec() {
    let hw = sample_hardware();
    assert!(hw.meets_minimum_spec());
    assert!(hw.unmet_requirements().is_empty());
}

#[test]
fn hardware_below_minimum_cpu_cores() {
    let mut hw = sample_hardware();
    hw.cpu_cores = 1;
    assert!(!hw.meets_minimum_spec());
    assert!(hw.unmet_requirements().contains(&"cpu_cores < 2"));
}

#[test]
fn hardware_below_minimum_cpu_clock() {
    let mut hw = sample_hardware();
    hw.cpu_clock_mhz = 500;
    assert!(!hw.meets_minimum_spec());
    assert!(hw.unmet_requirements().iter().any(|s| s.contains("1 GHz")));
}

#[test]
fn hardware_below_minimum_ram() {
    let mut hw = sample_hardware();
    hw.ram_bytes = 2_000_000_000;
    assert!(!hw.meets_minimum_spec());
    assert!(hw.unmet_requirements().iter().any(|s| s.contains("4 GB")));
}

#[test]
fn hardware_below_minimum_storage() {
    let mut hw = sample_hardware();
    hw.storage_bytes = 10_000_000_000;
    assert!(!hw.meets_minimum_spec());
    assert!(hw.unmet_requirements().iter().any(|s| s.contains("50 GB")));
}

#[test]
fn hardware_below_minimum_network() {
    let mut hw = sample_hardware();
    hw.network_bandwidth_bps = 500_000;
    assert!(!hw.meets_minimum_spec());
    assert!(hw.unmet_requirements().iter().any(|s| s.contains("1 Mb/s")));
}

#[test]
fn hardware_exactly_at_minimum() {
    let hw = HardwareCapabilities {
        cpu_cores: 2,
        cpu_clock_mhz: 1_000,
        ram_bytes: 4_000_000_000,
        storage_bytes: 50_000_000_000,
        network_bandwidth_bps: 1_000_000,
        gpu_available: false,
        gpu_vram_bytes: None,
    };
    assert!(hw.meets_minimum_spec());
}

#[test]
fn hardware_with_gpu() {
    let hw = HardwareCapabilities {
        gpu_available: true,
        gpu_vram_bytes: Some(8_000_000_000),
        ..sample_hardware()
    };
    assert!(hw.meets_minimum_spec());
    assert!(hw.gpu_available);
    assert_eq!(hw.gpu_vram_bytes, Some(8_000_000_000));
}

#[test]
fn hardware_multiple_failures() {
    let hw = HardwareCapabilities {
        cpu_cores: 1,
        cpu_clock_mhz: 500,
        ram_bytes: 1_000_000_000,
        storage_bytes: 1_000_000_000,
        network_bandwidth_bps: 100_000,
        gpu_available: false,
        gpu_vram_bytes: None,
    };
    assert!(!hw.meets_minimum_spec());
    assert_eq!(hw.unmet_requirements().len(), 5);
}

#[test]
fn hardware_display() {
    let hw = sample_hardware();
    let s = hw.to_string();
    assert!(s.contains("4C@2400MHz"), "got: {s}");
    assert!(s.contains("RAM"), "got: {s}");
}

#[test]
fn hardware_serde_roundtrip() {
    let hw = sample_hardware();
    let json = serde_json::to_string(&hw).expect("test: serialize");
    let back: HardwareCapabilities = serde_json::from_str(&json).expect("test: deserialize");
    assert_eq!(hw, back);
}

// --- Validation helpers ---

#[test]
fn validate_blake3_hash_correct() {
    let data = b"hello hypermesh";
    let hash = compute_blake3_hash(data);
    assert!(validate_blake3_hash(&hash, data));
}

#[test]
fn validate_blake3_hash_incorrect() {
    let data = b"hello hypermesh";
    let hash = compute_blake3_hash(data);
    assert!(!validate_blake3_hash(&hash, b"different data"));
}

#[test]
fn validate_blake3_hash_empty() {
    let hash = compute_blake3_hash(b"");
    assert!(validate_blake3_hash(&hash, b""));
}

#[test]
fn compute_blake3_hash_deterministic() {
    let data = b"test data";
    let hash1 = compute_blake3_hash(data);
    let hash2 = compute_blake3_hash(data);
    assert_eq!(hash1, hash2);
}

#[test]
fn validate_node_id_valid() {
    assert!(validate_node_id(&NodeId::from_public_key(b"test-key")));
    assert!(validate_node_id(&NodeId::from_bytes([1u8; 32])));
}

#[test]
fn validate_node_id_zeroed() {
    assert!(!validate_node_id(&NodeId::zeroed()));
}

#[test]
fn validate_asset_id_valid() {
    assert!(validate_asset_id(&AssetId::from("asset-001")));
}

#[test]
fn validate_asset_id_empty() {
    assert!(!validate_asset_id(&AssetId::from("")));
}

// --- ShardCommitment ---

#[test]
fn shard_commitment_compute_and_verify() {
    let data = b"shard0:node-a,shard1:node-b,shard2:node-c";
    let commitment = ShardCommitment::compute(data);
    assert!(commitment.verify(data));
    assert!(!commitment.verify(b"different placements"));
}

#[test]
fn shard_commitment_deterministic() {
    let data = b"sorted placement data";
    let c1 = ShardCommitment::compute(data);
    let c2 = ShardCommitment::compute(data);
    assert_eq!(c1, c2);
}

#[test]
fn shard_commitment_from_bytes_roundtrip() {
    let data = b"test";
    let commitment = ShardCommitment::compute(data);
    let rebuilt = ShardCommitment::from_bytes(*commitment.as_bytes());
    assert_eq!(commitment, rebuilt);
}

#[test]
fn shard_commitment_display() {
    let commitment = ShardCommitment::compute(b"test");
    let s = commitment.to_string();
    assert!(s.starts_with("ShardCommit("), "got: {s}");
}

// --- StorageType ---

#[test]
fn storage_type_display() {
    assert_eq!(StorageType::Nvme.to_string(), "NVMe");
    assert_eq!(StorageType::Ssd.to_string(), "SSD");
    assert_eq!(StorageType::Hdd.to_string(), "HDD");
    assert_eq!(StorageType::Unknown.to_string(), "Unknown");
}
