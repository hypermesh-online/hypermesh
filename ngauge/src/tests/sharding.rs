// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

#[test]
fn test_sharding_config() {
    let config = ShardingConfig::default();
    assert_eq!(config.total_shards(), 14); // 10 + 4
    assert_eq!(config.min_shards_for_reconstruction(), 10);
    config.validate().expect("test: validate config");
}

#[test]
fn test_shard_and_reconstruct() {
    let sharder = Sharder::default().expect("test: create sharder");
    let data = b"Hello, World! This is test data for sharding.".repeat(100);

    let (shards, stats) = sharder.shard(&data).expect("test: shard data");
    assert_eq!(shards.len(), 14); // 10 data + 4 parity
    assert_eq!(stats.data_shards, 10);
    assert_eq!(stats.parity_shards, 4);

    // Verify all shards
    for shard in &shards {
        assert!(shard.verify());
    }

    // Test 1: Reconstruct from all shards
    let reconstructed = sharder
        .reconstruct(&shards)
        .expect("test: reconstruct from all shards");
    assert_eq!(reconstructed, data);

    // Test 2: Reconstruct from minimum data shards (no parity needed)
    let data_shards: Vec<_> = shards
        .iter()
        .filter(|s| !s.metadata.is_parity)
        .cloned()
        .collect();

    let reconstructed = sharder
        .reconstruct(&data_shards)
        .expect("test: reconstruct from data shards");
    assert_eq!(reconstructed, data);
}

#[test]
fn test_reed_solomon_recovery() {
    let sharder = Sharder::default().expect("test: create sharder");
    let data = b"Reed-Solomon recovery test data! ".repeat(500);

    let (shards, _) = sharder.shard(&data).expect("test: shard data");

    // Test recovering with 4 missing shards (using parity)
    // Keep first 10 shards (mix of data and parity)
    let partial_shards: Vec<_> = shards.iter().take(10).cloned().collect();

    let reconstructed = sharder
        .reconstruct(&partial_shards)
        .expect("test: reconstruct from partial");
    assert_eq!(reconstructed, data);

    // Test with different missing shard patterns
    // Missing shards 2, 5, 8, 11 (3 data, 1 parity)
    let partial_shards: Vec<_> = shards
        .iter()
        .enumerate()
        .filter(|(i, _)| !matches!(i, 2 | 5 | 8 | 11))
        .map(|(_, s)| s.clone())
        .collect();

    let reconstructed = sharder
        .reconstruct(&partial_shards)
        .expect("test: reconstruct from pattern");
    assert_eq!(reconstructed, data);
}

#[test]
fn test_recovery_without_the_last_data_shard() {
    let sharder = Sharder::default().expect("test: create sharder");
    // Not a multiple of 10, so the data is padded.
    let data = vec![7u8; 10_003];
    let (shards, _) = sharder.shard(&data).expect("test: shard data");
    let without_last: Vec<_> = shards
        .iter()
        .filter(|s| s.metadata.index != 9)
        .cloned()
        .collect();

    assert!(sharder.reconstruct(&without_last).is_err());
    let rebuilt = sharder
        .reconstruct_sized(&without_last, data.len())
        .expect("test: reconstruct from the recorded length");
    assert_eq!(rebuilt, data);
}

#[test]
fn test_out_of_range_index_is_an_error() {
    let sharder = Sharder::default().expect("test: create sharder");
    let (mut shards, _) = sharder.shard(&[1u8; 100]).expect("test: shard data");
    shards[0].metadata.index = 14;
    assert!(sharder.reconstruct_sized(&shards, 100).is_err());
}

#[test]
fn test_maximum_shard_loss() {
    let config = ShardingConfig {
        data_shards: 10,
        parity_shards: 4,
        target_shard_size: 1024,
    };
    let sharder = Sharder::new(config).expect("test: create sharder with config");
    let data = vec![42u8; 10240]; // 10KB of data

    let (shards, _) = sharder.shard(&data).expect("test: shard data");

    // Test with exactly 4 shards missing (maximum allowed)
    // Drop last 4 shards (all parity shards)
    let partial_shards: Vec<_> = shards.iter().take(10).cloned().collect();

    let reconstructed = sharder
        .reconstruct(&partial_shards)
        .expect("test: reconstruct from max loss");
    assert_eq!(reconstructed, data);

    // Test that we can't recover with 5 shards missing
    let insufficient_shards: Vec<_> = shards.iter().take(9).cloned().collect();

    assert!(sharder.reconstruct(&insufficient_shards).is_err());
}

#[test]
fn test_shard_integrity() {
    let sharder = Sharder::default().expect("test: create sharder");
    let data = vec![0u8; 10000];

    let (shards, _) = sharder.shard(&data).expect("test: shard data");

    // All shards should verify
    for shard in &shards {
        assert!(shard.verify());
    }

    // Corrupt a shard
    let mut corrupted = shards[0].clone();
    corrupted.data[0] ^= 1;
    assert!(!corrupted.verify());
}

#[test]
fn test_insufficient_shards() {
    let sharder = Sharder::default().expect("test: create sharder");
    let data = b"Test data";

    let (shards, _) = sharder.shard(data).expect("test: shard data");

    // Try to reconstruct with too few shards
    let result = sharder.reconstruct(&shards[0..5]);
    assert!(result.is_err());
}

#[test]
fn test_sharding_stats() {
    let sharder = Sharder::default().expect("test: create sharder");
    let data = vec![0u8; 100000];

    let (_shards, stats) = sharder.shard(&data).expect("test: shard data");
    assert_eq!(stats.original_size, 100000);
    assert!(stats.total_shard_size > stats.original_size);
    assert!(stats.redundancy_factor > 1.0);
    assert!(stats.throughput_mbps > 0.0);
}

#[test]
fn test_shard_reconstruct_small_data() {
    // Regression: when data.len() < data_shards, padding spans multiple
    // shards and the old per-shard original_size calculation via
    // saturating_sub produced the wrong total, corrupting reconstruction.
    let sharder = Sharder::default().expect("test: sharder"); // 10+4
    for size in [1, 3, 5, 7, 9, 10, 11, 15, 20, 25, 30, 35, 40, 50] {
        let data = vec![0xABu8; size];
        let (shards, _) = sharder.shard(&data).expect("test: shard");
        let reconstructed = sharder.reconstruct(&shards).expect("test: reconstruct");
        assert_eq!(
            reconstructed.len(),
            data.len(),
            "Size {} length mismatch: got {} expected {}",
            size,
            reconstructed.len(),
            data.len()
        );
        assert_eq!(reconstructed, data, "Size {size} data mismatch");
    }
}

#[test]
fn test_adaptive_sharding_small_asset() {
    // < 1MB should get RS(4,2)
    let config = ShardingConfig::adaptive_for_size(500_000);
    assert_eq!(config.data_shards, 4);
    assert_eq!(config.parity_shards, 2);

    let sharder = Sharder::new(config).expect("test: adaptive sharder");
    let data = vec![0xABu8; 500];
    let (shards, stats) = sharder.shard(&data).expect("test: shard small");
    assert_eq!(shards.len(), 6);
    assert_eq!(stats.data_shards, 4);
    assert_eq!(stats.parity_shards, 2);

    let reconstructed = sharder.reconstruct(&shards).expect("test: reconstruct");
    assert_eq!(reconstructed, data);
}

#[test]
fn test_adaptive_sharding_medium_asset() {
    // 50MB should get RS(10,4)
    let config = ShardingConfig::adaptive_for_size(50_000_000);
    assert_eq!(config.data_shards, 10);
    assert_eq!(config.parity_shards, 4);
}

#[test]
fn test_adaptive_sharding_large_asset() {
    // 500MB should get RS(20,8)
    let config = ShardingConfig::adaptive_for_size(500_000_000);
    assert_eq!(config.data_shards, 20);
    assert_eq!(config.parity_shards, 8);
}

#[test]
fn test_custom_config() {
    let config = ShardingConfig {
        data_shards: 6,
        parity_shards: 2,
        target_shard_size: 1024,
    };

    let sharder = Sharder::new(config).expect("test: create sharder with config");
    let data = vec![1u8; 5000];

    let (shards, stats) = sharder.shard(&data).expect("test: shard data");
    assert_eq!(shards.len(), 8); // 6 + 2
    assert_eq!(stats.data_shards, 6);
    assert_eq!(stats.parity_shards, 2);
}
