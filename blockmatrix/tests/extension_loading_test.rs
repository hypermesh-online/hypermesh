// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The plug-in host: what it allows a plug-in, and that it starts empty

use blockmatrix::assets::core::AssetManager;
use blockmatrix::extensions::security::{
    IsolationLevel, ResourceQuotas, ResourceUsage, SecurityConfig, SecurityManager,
};
use blockmatrix::extensions::{
    ExtensionCapability, ExtensionCategory, ExtensionManager, ExtensionManagerConfig,
    ExtensionMetadata, ResourceLimits,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

#[tokio::test]
async fn test_extension_resource_limits() {
    // Create security manager with strict limits
    let security_config = SecurityConfig {
        enforcement_enabled: true,
        anomaly_detection: false,
        default_isolation: IsolationLevel::Process,
        max_violations: 5,
    };

    let security_manager = SecurityManager::new(security_config);

    // Create extension metadata
    let metadata = ExtensionMetadata {
        id: "test-ext".to_string(),
        name: "Test Extension".to_string(),
        version: semver::Version::parse("1.0.0").unwrap(),
        description: "Test".to_string(),
        author: "Test".to_string(),
        license: "MIT".to_string(),
        homepage: None,
        category: ExtensionCategory::AssetLibrary,
        hypermesh_version: semver::Version::parse("1.0.0").unwrap(),
        dependencies: vec![],
        required_capabilities: HashSet::from([ExtensionCapability::AssetManagement]),
        provided_assets: vec![],
        certificate_fingerprint: None,
        config_schema: None,
    };

    // Create restrictive quotas
    let quotas = ResourceQuotas {
        cpu_percent: 10.0,
        memory_bytes: 100 * 1024 * 1024,   // 100MB
        storage_bytes: 1024 * 1024 * 1024, // 1GB
        network_bandwidth: 1024 * 1024,    // 1MB/s
        file_descriptors: 100,
        max_threads: 10,
        ops_per_second: 100,
    };

    // Create security context
    security_manager
        .create_context(
            "test-ext".to_string(),
            &metadata,
            HashSet::from([ExtensionCapability::AssetManagement]),
            quotas,
        )
        .await
        .unwrap();

    // Update with usage within limits
    let usage = ResourceUsage {
        cpu_percent: 5.0,
        memory_bytes: 50 * 1024 * 1024,
        storage_bytes: 100 * 1024 * 1024,
        network_bytes: 0,
        file_descriptors: 10,
        thread_count: 5,
        ops_per_second: 50.0,
        last_update: Some(std::time::SystemTime::now()),
    };

    security_manager
        .update_usage("test-ext", usage)
        .await
        .unwrap();

    // Check resource usage is OK
    assert!(security_manager
        .check_resource_usage("test-ext")
        .await
        .is_ok());

    // Update with excessive usage
    let excessive_usage = ResourceUsage {
        cpu_percent: 50.0,               // Exceeds 10% limit
        memory_bytes: 200 * 1024 * 1024, // Exceeds 100MB limit
        ..Default::default()
    };

    security_manager
        .update_usage("test-ext", excessive_usage)
        .await
        .unwrap();

    // Check should fail
    assert!(security_manager
        .check_resource_usage("test-ext")
        .await
        .is_err());

    // Record violations
    for i in 0..3 {
        security_manager
            .record_violation("test-ext", "resource_limit", &format!("Violation {}", i))
            .await;
    }

    // Check metrics
    let metrics = security_manager.get_metrics("test-ext").await.unwrap();
    assert_eq!(metrics.violations, 3);

    println!("Resource limits test completed successfully!");
}

#[tokio::test]
async fn test_extension_manager_integration() {
    // Create complete extension manager
    let asset_manager = Arc::new(AssetManager::new());

    let config = ExtensionManagerConfig {
        extension_dirs: vec![PathBuf::from("../catalog/target/debug")],
        auto_load: false, // Manual loading for test
        verify_signatures: false,
        max_extensions: 10,
        global_limits: ResourceLimits::default(),
        allowed_capabilities: HashSet::from([
            ExtensionCapability::AssetManagement,
            ExtensionCapability::VMExecution,
            ExtensionCapability::NetworkAccess,
        ]),
    };

    let manager = ExtensionManager::new(asset_manager, config);

    // List extensions (should be empty initially)
    let extensions = manager.list_extensions().await;
    assert_eq!(extensions.len(), 0);

    println!("Extension manager integration test completed!");
}
