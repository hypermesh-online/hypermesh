// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[tokio::test]
async fn test_complete_pipeline() {
    let pipeline = AssetPipeline::default().expect("test: expected success");

    let asset = Asset {
        id: "test-asset-1".to_string(),
        data: b"Hello, World! ".repeat(1000),
        metadata: crate::assets::pipeline::PipelineInputMetadata {
            name: "test.txt".to_string(),
            content_type: "text/plain".to_string(),
            size: 14000,
            created_at: 1234567890,
            custom: std::collections::HashMap::new(),
        },
    };

    let original_data = asset.data.clone();
    let processed = pipeline
        .process_asset(asset)
        .await
        .expect("test: async operation");

    // Verify processing
    assert_eq!(processed.asset_id, "test-asset-1");
    assert!(!processed.shards.is_empty());
    // Default config is quantum_resistant=true → Kyber key
    assert!(matches!(
        processed.decryption_key,
        DecryptionKey::Kyber { .. }
    ));
    assert!(processed.stats.total_throughput_mbps > 0.0);

    // Reconstruct and verify
    let reconstructed = pipeline
        .reconstruct_asset(&processed)
        .await
        .expect("test: async operation");
    assert_eq!(reconstructed, original_data);
}

#[tokio::test]
async fn test_pipeline_with_large_data() {
    let pipeline = AssetPipeline::default().expect("test: expected success");

    // 10MB of data
    let data = vec![42u8; 10 * 1024 * 1024];
    let asset = Asset {
        id: "large-asset".to_string(),
        data: data.clone(),
        metadata: crate::assets::pipeline::PipelineInputMetadata {
            name: "large.bin".to_string(),
            content_type: "application/octet-stream".to_string(),
            size: data.len(),
            created_at: 1234567890,
            custom: std::collections::HashMap::new(),
        },
    };

    let processed = pipeline
        .process_asset(asset)
        .await
        .expect("test: async operation");

    // How fast depends on the machine and on what else it does; that is for a benchmark.
    assert!(processed.stats.total_throughput_mbps > 0.0);

    // Reconstruct and verify
    let reconstructed = pipeline
        .reconstruct_asset(&processed)
        .await
        .expect("test: async operation");
    assert_eq!(reconstructed, data);
}

#[tokio::test]
async fn test_pipeline_stages_disabled() {
    let config = PipelineConfig {
        stages_enabled: PipelineStages {
            compression: false,
            encryption: false,
            sharding: false,
            distribution: false,
        },
        ..Default::default()
    };

    let pipeline = AssetPipeline::new(config).expect("test: creation");

    let asset = Asset {
        id: "test".to_string(),
        data: b"Test data".to_vec(),
        metadata: crate::assets::pipeline::PipelineInputMetadata {
            name: "test.txt".to_string(),
            content_type: "text/plain".to_string(),
            size: 9,
            created_at: 1234567890,
            custom: std::collections::HashMap::new(),
        },
    };

    let original_data = asset.data.clone();
    let processed = pipeline
        .process_asset(asset)
        .await
        .expect("test: async operation");

    // Should still work but with minimal processing
    let reconstructed = pipeline
        .reconstruct_asset(&processed)
        .await
        .expect("test: async operation");
    assert_eq!(reconstructed, original_data);
}

#[tokio::test]
async fn test_pipeline_stats() {
    let pipeline = AssetPipeline::default().expect("test: expected success");

    let data = vec![0u8; 100000];
    let asset = Asset {
        id: "stats-test".to_string(),
        data: data.clone(),
        metadata: crate::assets::pipeline::PipelineInputMetadata {
            name: "stats.bin".to_string(),
            content_type: "application/octet-stream".to_string(),
            size: data.len(),
            created_at: 1234567890,
            custom: std::collections::HashMap::new(),
        },
    };

    let processed = pipeline
        .process_asset(asset)
        .await
        .expect("test: async operation");

    // Verify all stats are populated
    assert_eq!(processed.stats.original_size, 100000);
    assert!(processed.stats.final_size > 0);
    // total_duration_ms is a wall-clock measurement: a small asset through
    // Compress→Encrypt→Shard can complete in under a millisecond, so 0 is a
    // valid reading. Assert throughput is a finite, non-negative number
    // instead of a fragile `> 0` on the millisecond clock.
    assert!(processed.stats.total_throughput_mbps.is_finite());
    assert!(processed.stats.total_throughput_mbps >= 0.0);
    assert!(processed.stats.compression.ratio > 0.0);
    assert!(processed.stats.encryption.encrypted_size > 0);
    assert!(processed.stats.sharding.data_shards > 0);
    // P4: the pipeline no longer computes placement, so distribution stats
    // are empty here — placement is the store path's concern.
    assert_eq!(processed.stats.distribution.shards_distributed, 0);
    assert!(processed.distributed.placements.is_empty());
}

#[tokio::test]
async fn test_custom_sharding_config() {
    let config = PipelineConfig {
        sharding: ShardingConfig {
            data_shards: 6,
            parity_shards: 2,
            target_shard_size: 1024,
        },
        ..Default::default()
    };

    let pipeline = AssetPipeline::new(config).expect("test: creation");

    let asset = Asset {
        id: "custom-shards".to_string(),
        data: vec![1u8; 5000],
        metadata: crate::assets::pipeline::PipelineInputMetadata {
            name: "custom.bin".to_string(),
            content_type: "application/octet-stream".to_string(),
            size: 5000,
            created_at: 1234567890,
            custom: std::collections::HashMap::new(),
        },
    };

    let original_data = asset.data.clone();
    let processed = pipeline
        .process_asset(asset)
        .await
        .expect("test: async operation");

    assert_eq!(processed.stats.sharding.data_shards, 6);
    assert_eq!(processed.stats.sharding.parity_shards, 2);
    assert_eq!(processed.shards.len(), 8);

    let reconstructed = pipeline
        .reconstruct_asset(&processed)
        .await
        .expect("test: async operation");
    assert_eq!(reconstructed, original_data);
}

/// Build a fixed test asset with `data` (helper for the privacy tests).
fn privacy_test_asset(id: &str, data: Vec<u8>) -> Asset {
    let size = data.len();
    Asset {
        id: id.to_string(),
        data,
        metadata: crate::assets::pipeline::PipelineInputMetadata {
            name: "clip.bin".to_string(),
            content_type: "application/octet-stream".to_string(),
            size,
            created_at: 1234567890,
            custom: std::collections::HashMap::new(),
        },
    }
}

/// Concatenate all shard bytes (index order) for comparing whether the
/// underlying blob changed between privacy modes.
fn concat_shards(processed: &ProcessedAsset) -> Vec<u8> {
    let mut shards: Vec<&Shard> = processed.shards.iter().collect();
    shards.sort_by_key(|s| (s.metadata.is_parity, s.metadata.index));
    let mut blob = Vec::new();
    for s in shards {
        blob.extend_from_slice(&s.data);
    }
    blob
}

/// F5 regression: a Public (Unbounded) asset is processed as
/// content-addressed *cleartext* shards — no encryption key to custody.
/// Proof: (1) the same input yields DIFFERENT shard bytes for PUBLIC vs
/// PRIVATE (encryption changed them), and (2) the PUBLIC asset reconstructs
/// through the decryption-disabled reverse pipeline with NO key material.
#[tokio::test]
async fn test_public_asset_produces_cleartext_shards() {
    let data = {
        let marker = b"HYPERMESH-CLEARTEXT-MARKER-0123456789";
        let mut d = Vec::new();
        for _ in 0..200 {
            d.extend_from_slice(marker);
        }
        d
    };

    let pipeline = AssetPipeline::default().expect("test: pipeline");

    let public = pipeline
        .process_asset_with_privacy(
            privacy_test_asset("public-cleartext", data.clone()),
            hypermesh_lib::PrivacyMode::PUBLIC,
        )
        .await
        .expect("test: public pipeline");

    let private = pipeline
        .process_asset_with_privacy(
            privacy_test_asset("private-encrypted", data.clone()),
            hypermesh_lib::PrivacyMode::PRIVATE,
        )
        .await
        .expect("test: private pipeline");

    // Identical input, identical RS parameters — the only difference is the
    // encryption stage. Cleartext (Public) and ciphertext (Private) shard
    // bytes MUST differ.
    assert_ne!(
        concat_shards(&public),
        concat_shards(&private),
        "cleartext (Public) and encrypted (Private) shards must differ"
    );
    // Private produced a real Kyber key to custody; Public did not encrypt.
    assert!(matches!(
        private.decryption_key,
        DecryptionKey::Kyber { .. }
    ));

    // The cleartext fetch path reconstructs with encryption disabled and
    // NO key material — the defining property of a Public asset.
    let mut config = PipelineConfig::default();
    config.stages_enabled.encryption = false;
    let cleartext_pipeline = AssetPipeline::new(config).expect("test: cleartext pipeline");
    let reconstructed = cleartext_pipeline
        .reconstruct_asset(&public)
        .await
        .expect("test: reconstruct cleartext");
    assert_eq!(reconstructed, data);
}

/// A Private (Bounded) asset takes the encrypting path — a real Kyber
/// `DecryptionKey` is produced and the asset round-trips through the
/// encrypting reverse pipeline.
#[tokio::test]
async fn test_private_asset_encrypts_shards() {
    let data = vec![7u8; 8000];
    let pipeline = AssetPipeline::default().expect("test: pipeline");

    let processed = pipeline
        .process_asset_with_privacy(
            privacy_test_asset("private-encrypted", data.clone()),
            hypermesh_lib::PrivacyMode::PRIVATE,
        )
        .await
        .expect("test: private pipeline");

    assert!(matches!(
        processed.decryption_key,
        DecryptionKey::Kyber { .. }
    ));

    let reconstructed = pipeline
        .reconstruct_asset(&processed)
        .await
        .expect("test: reconstruct private");
    assert_eq!(reconstructed, data);
}

#[test]
fn a_padded_size_gives_little_of_the_size_away() {
    for small in [0, 1, 900, SMALLEST - TAG] {
        assert_eq!(padded_size(small) + TAG, SMALLEST, "{small}");
    }
    for size in [20_000, 36_000, 1_000_003, 123_456_789] {
        let padded = padded_size(size);
        assert!(
            padded >= size && padded <= size + size / 8,
            "{size}: {padded}"
        );
        assert_eq!(padded_size(padded), padded, "{size}");
    }
    assert_eq!(padded_size(1_000_003), padded_size(1_001_000));
}
