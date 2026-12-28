// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

#[test]
fn test_content_based_hashing() {
    // Same data should produce same ID
    let data1 = AssetData {
        config: vec![1, 2, 3],
        definition: vec![4, 5, 6],
        metadata: vec![7, 8, 9],
    };

    let data2 = AssetData {
        config: vec![1, 2, 3],
        definition: vec![4, 5, 6],
        metadata: vec![7, 8, 9],
    };

    let id1 = AssetRegistration::from_asset_data(
        &data1,
        NetworkScope::Global,
        AssetCategory::BaseSystem(BaseSystemType::Cpu),
    );

    let id2 = AssetRegistration::from_asset_data(
        &data2,
        NetworkScope::Global,
        AssetCategory::BaseSystem(BaseSystemType::Cpu),
    );

    // Same data, same network, same category = same ID
    assert_eq!(id1.content_hash, id2.content_hash);
}

#[test]
fn test_network_scoping() {
    let data = AssetData {
        config: vec![1, 2, 3],
        definition: vec![4, 5, 6],
        metadata: vec![7, 8, 9],
    };

    let global_id = AssetRegistration::from_asset_data(
        &data,
        NetworkScope::Global,
        AssetCategory::BaseSystem(BaseSystemType::Cpu),
    );

    let registry_id = AssetRegistration::from_asset_data(
        &data,
        NetworkScope::Registry(RegistryId([1u8; 32])),
        AssetCategory::BaseSystem(BaseSystemType::Cpu),
    );

    // Same data but different network scope = different ID
    assert_ne!(global_id.content_hash, registry_id.content_hash);

    // Global assets can exist in any network
    assert!(global_id.can_exist_in_network(&NetworkScope::Global));
    assert!(global_id.can_exist_in_network(&NetworkScope::Registry(RegistryId([2u8; 32]))));

    // Registry assets only exist in their specific registry
    assert!(!registry_id.can_exist_in_network(&NetworkScope::Global));
    assert!(registry_id.can_exist_in_network(&NetworkScope::Registry(RegistryId([1u8; 32]))));
    assert!(!registry_id.can_exist_in_network(&NetworkScope::Registry(RegistryId([2u8; 32]))));
}

#[test]
fn test_security_boundaries() {
    let data = AssetData {
        config: vec![],
        definition: vec![],
        metadata: vec![],
    };

    // Base system assets can exist in global or registry scope
    let system_global = AssetRegistration::from_asset_data(
        &data,
        NetworkScope::Global,
        AssetCategory::BaseSystem(BaseSystemType::Cpu),
    );
    assert!(system_global.validate_security_boundary().is_ok());

    let system_registry = AssetRegistration::from_asset_data(
        &data,
        NetworkScope::Registry(RegistryId([1u8; 32])),
        AssetCategory::BaseSystem(BaseSystemType::Cpu),
    );
    assert!(system_registry.validate_security_boundary().is_ok());

    // Base system assets cannot exist in private scope
    let system_private = AssetRegistration::from_asset_data(
        &data,
        NetworkScope::Private(NodeFingerprint([1u8; 32])),
        AssetCategory::BaseSystem(BaseSystemType::Cpu),
    );
    assert!(system_private.validate_security_boundary().is_err());

    // Application assets can exist in any scope
    let app_private = AssetRegistration::from_asset_data(
        &data,
        NetworkScope::Private(NodeFingerprint([1u8; 32])),
        AssetCategory::Application(ApplicationDomain {
            domain_name: "test".to_string(),
            domain_hash: [0u8; 32],
        }),
    );
    assert!(app_private.validate_security_boundary().is_ok());
}

#[test]
fn test_content_verification() {
    let data = AssetData {
        config: vec![1, 2, 3],
        definition: vec![4, 5, 6],
        metadata: vec![7, 8, 9],
    };

    let asset_id = AssetRegistration::from_asset_data(
        &data,
        NetworkScope::Global,
        AssetCategory::BaseSystem(BaseSystemType::Memory),
    );

    // Verify with same data
    assert!(asset_id.verify_content(&data));

    // Verify with different data
    let different_data = AssetData {
        config: vec![9, 8, 7],
        definition: vec![6, 5, 4],
        metadata: vec![3, 2, 1],
    };
    assert!(!asset_id.verify_content(&different_data));
}

#[test]
fn test_short_id() {
    let data = AssetData {
        config: vec![1, 2, 3],
        definition: vec![4, 5, 6],
        metadata: vec![7, 8, 9],
    };
    let asset_id = AssetRegistration::from_asset_data(
        &data,
        NetworkScope::Global,
        AssetCategory::BaseSystem(BaseSystemType::Container),
    );
    let short_id = asset_id.short_id();
    assert!(short_id.starts_with("G:")); // Global scope
}

#[test]
fn test_node_fingerprint_from_node_id() {
    let node_id = hypermesh_lib::NodeId::from_public_key(b"test-falcon-key");
    let fingerprint = NodeFingerprint::from(node_id);
    assert_eq!(&fingerprint.0, node_id.as_bytes());
}

#[test]
fn test_network_scope_from_identity() {
    let node_id = hypermesh_lib::NodeId::from_bytes([0xBB; 32]);
    let scope = hypermesh_lib::IdentityScope::private_network();
    let identity = hypermesh_lib::ScopedIdentity::new_node(node_id, scope);

    let net_scope = NetworkScope::from_identity(&identity);
    match net_scope {
        NetworkScope::Private(fp) => {
            assert_eq!(&fp.0, node_id.as_bytes());
        }
        other => unreachable!("Expected NetworkScope::Private, got: {:?}", other),
    }
}

#[test]
fn test_network_scope_from_identity_preserves_bytes() {
    let node_id = hypermesh_lib::NodeId::from_public_key(b"some-key-material");
    let identity = hypermesh_lib::ScopedIdentity::new_node(
        node_id,
        hypermesh_lib::IdentityScope::anonymous_device(),
    );

    let net_scope = NetworkScope::from_identity(&identity);
    let expected_fp = NodeFingerprint::from(node_id);
    assert_eq!(net_scope, NetworkScope::Private(expected_fp));
}
