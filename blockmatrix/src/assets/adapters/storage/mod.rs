// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Storage Asset Adapter with distributed sharding and encryption
//!
//! Features:
//! - Block device management (NVMe, SSD, HDD)
//! - Distributed storage pools with replication
//! - Content-aware sharding and deduplication
//! - Encryption at rest with Kyber quantum-resistant crypto
//! - Storage health monitoring and predictive maintenance
//! - PoSpace proof validation for storage commitment

// Module declarations
mod adapter;
mod allocation;
mod devices;
mod distribution;
mod encryption;
mod sharding;

// Re-exports for public API
pub use self::adapter::StorageAssetAdapter;
pub use self::allocation::{PoolHealthStatus, StorageAllocation, StoragePool, StorageUsageStats};
pub use self::devices::{SmartData, StorageDevice, StorageHealthMetrics, StorageStatus};
pub use self::distribution::generate_proxy_address;
pub use self::encryption::create_kyber_encryption_key;
pub use self::sharding::{ShardingAlgorithm, ShardingConfig};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::core::{
        AssetAllocationRequest, AssetType, PrivacyMode, SpaceProof, StakeProof, StateProof,
        StorageRequirements, TimeProof, WorkProof,
    };
    use std::collections::HashMap;
    use std::time::{Duration, SystemTime};

    /// For half of what is free on the disk of this machine that has most.
    async fn create_test_storage_request() -> AssetAllocationRequest {
        let (_, disks) = devices::detect_storage_configuration().await;
        let disk = disks
            .values()
            .max_by_key(|disk| disk.available_capacity_bytes)
            .expect("test: a disk");
        // Create TimeProof with valid hash
        let network_time_offset = Duration::from_secs(10);
        let time_verification_timestamp = SystemTime::now();
        let nonce = 42u64;

        let mut hasher = blake3::Hasher::new();
        hasher.update(&network_time_offset.as_micros().to_le_bytes());
        let timestamp_micros = time_verification_timestamp
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_micros())
            .unwrap_or(0);
        hasher.update(&timestamp_micros.to_le_bytes());
        hasher.update(&nonce.to_le_bytes());
        let proof_hash = hasher.finalize().as_bytes().to_vec();

        AssetAllocationRequest {
            asset_type: AssetType::Storage,
            requested_resources: crate::assets::core::ResourceRequirements {
                storage_usage: Some(StorageRequirements {
                    size_bytes: disk.available_capacity_bytes / 2,
                    storage_type: disk.storage_type.clone(),
                    min_iops: Some(disk.max_iops),
                    min_bandwidth_mbps: Some(disk.max_throughput_mbps),
                    durability_replicas: 1,
                }),
                ..Default::default()
            },
            privacy_level: PrivacyMode::PRIVATE,
            // StateProof::new expects: (stake, time, space, work)
            state_proof: StateProof::new(
                StakeProof {
                    stake_holder: "test-holder".to_string(),
                    stake_holder_id: "test-holder-id".to_string(),
                    stake_timestamp: SystemTime::now(),
                },
                TimeProof {
                    network_time_offset,
                    time_verification_timestamp,
                    nonce,
                    proof_hash,
                },
                SpaceProof {
                    node_id: "test-node".to_string(),
                    storage_path: "/test/storage".to_string(),
                    total_size: 100 * 1024 * 1024 * 1024,
                    total_storage: 200 * 1024 * 1024 * 1024,
                    file_hash: "test_storage_hash".to_string(),
                    proof_timestamp: SystemTime::now(),
                },
                WorkProof {
                    owner_id: "test-worker".to_string(),
                    work_hash: *blake3::hash(b"test-work").as_bytes(),
                    workload_id: "test-workload".to_string(),
                    proof_timestamp: SystemTime::now(),
                },
            ),
            certificate_fingerprint: "test-cert".to_string(),
            duration_limit: Some(Duration::from_secs(3600)),
            tags: HashMap::new(),
        }
    }

    #[tokio::test]
    async fn test_storage_adapter_creation() {
        let adapter = StorageAssetAdapter::new().await;
        use crate::assets::core::AssetAdapter;
        assert_eq!(adapter.asset_type(), AssetType::Storage);
    }

    #[tokio::test]
    async fn test_storage_allocation() {
        use crate::assets::core::AssetAdapter;
        use crate::assets::core::{AssetCategory, BaseSystemType};
        let adapter = StorageAssetAdapter::new().await;
        let request = create_test_storage_request().await;

        let allocation = adapter
            .allocate_asset(&request)
            .await
            .expect("test: async operation");
        assert!(matches!(
            allocation.asset_id.category,
            AssetCategory::BaseSystem(BaseSystemType::Storage)
        ));

        // Test deallocation
        adapter
            .deallocate_asset(&allocation.asset_id)
            .await
            .expect("test: expected success");
    }

    #[tokio::test]
    async fn test_storage_health_check() {
        use crate::assets::core::AssetAdapter;
        let adapter = StorageAssetAdapter::new().await;
        let health = adapter.health_check().await.expect("test: async operation");

        assert!(health.healthy);
        assert!(health.performance_metrics.contains_key("total_capacity_gb"));
        assert!(health
            .performance_metrics
            .contains_key("average_health_percent"));
    }

    #[tokio::test]
    async fn test_storage_capabilities() {
        use crate::assets::core::AssetAdapter;
        let adapter = StorageAssetAdapter::new().await;
        let capabilities = adapter.get_capabilities();

        assert_eq!(capabilities.asset_type, AssetType::Storage);
        assert!(capabilities.supports_proxy_addressing);
        assert!(capabilities
            .features
            .contains(&"distributed_storage".to_string()));
        assert!(capabilities
            .features
            .contains(&"kyber_encryption".to_string()));
    }
}
