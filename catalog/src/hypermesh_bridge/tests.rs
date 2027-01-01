// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The bridge starts empty and reads the sizes packages state. Publishing through it needs
//! containers, which come after the beta; its tests are on the branch `archive/unused-2026-12`.

use super::{BridgeConfig, HyperMeshAssetRegistry};
use crate::registry::{AssetDiscovery, SearchQuery, SortCriteria};
use anyhow::Result;
use blockmatrix::assets::core::AssetManager;
use hypermesh_lib::PrivacyMode;
use std::sync::Arc;

#[tokio::test]
async fn test_hypermesh_bridge_creation() -> Result<()> {
    // Create HyperMesh AssetManager
    let asset_manager = Arc::new(AssetManager::new());

    // Configure bridge
    let bridge_config = BridgeConfig {
        _enable_state_proof: false, // Disable for testing
        _default_privacy: PrivacyMode::PRIVATE,
        _enable_zero_copy: true,
        _catalog_cache_size: 1000,
    };

    // Create HyperMesh-integrated registry
    let registry = HyperMeshAssetRegistry::_new(asset_manager, bridge_config).await?;

    // Test basic search
    let query = SearchQuery {
        query: "".to_string(),
        asset_type: None,
        tags: vec![],
        author: None,
        version: None,
        date_range: None,
        sort_by: SortCriteria::Name,
        limit: 10,
        offset: 0,
    };

    let results = registry.search(&query).await?;
    assert_eq!(results.total_count, 0, "New registry should have no assets");

    Ok(())
}

#[tokio::test]
async fn test_sizes_in_every_way_a_package_writes_them() -> Result<()> {
    let manager = Arc::new(AssetManager::new());
    let registry = HyperMeshAssetRegistry::_new(manager, BridgeConfig::default()).await?;
    let read = |size| registry._parse_memory_string(size);

    assert_eq!(read("256Mi")?, 256 << 20);
    assert_eq!(read("1.5 GB")?, 3 << 29);
    assert_eq!(read("1024")?, 1024);
    for wrong in ["", "Mi", "-1GB", "10 apples"] {
        assert!(read(wrong).is_err(), "{wrong}");
    }
    Ok(())
}
