// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::registry::asset_type::AssetTypeDefinition;
use crate::registry::{SearchQuery, SortCriteria};
use blockmatrix::proof_of_state::proof_of_state_integration::{
    SpaceProof, StakeProof, TimeProof, WorkProof,
};
use serde_json::json;
use std::time::Duration;

fn create_test_state_proof() -> StateProof {
    let stake_proof = StakeProof::new("test-holder".to_string(), "test-id".to_string());
    let space_proof = SpaceProof::new("test-node".to_string(), "/test".to_string(), 1024);
    let work_proof = WorkProof::from_work(
        "test-owner".to_string(),
        "test-workload".to_string(),
        b"work",
    );
    let time_proof = TimeProof::new(Duration::from_secs(10));
    StateProof::new(stake_proof, time_proof, space_proof, work_proof)
}

#[tokio::test]
async fn test_register_and_find_type() {
    let registry = CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        TrustPolicy::default(),
        RegistryConfig::default(),
    );

    let schema = json!({
        "type": "object",
        "properties": {
            "vin": { "type": "string" }
        }
    });

    let state_proof = create_test_state_proof();
    let type_def = AssetTypeDefinition::new("Vehicle".to_string(), schema, state_proof);

    let asset_id = registry
        .register_type(type_def)
        .await
        .expect("test: async operation");
    let found_id = registry
        .find_type("Vehicle")
        .await
        .expect("test: async operation");

    assert_eq!(asset_id, found_id);
}

#[tokio::test]
async fn test_search_types() {
    let registry = CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        TrustPolicy::default(),
        RegistryConfig::default(),
    );

    // Register multiple types
    for name in &["Vehicle", "VehicleInsurance", "Driver"] {
        let schema = json!({ "type": "object" });
        let state_proof = create_test_state_proof();
        let type_def = AssetTypeDefinition::new(name.to_string(), schema, state_proof);
        registry
            .register_type(type_def)
            .await
            .expect("test: async operation");
    }

    // Search for "Vehicle"
    let query = SearchQuery {
        query: "Vehicle".to_string(),
        ..Default::default()
    };

    let results = registry
        .search_types(&query)
        .await
        .expect("test: async operation");
    assert_eq!(results.results.len(), 2); // Vehicle and VehicleInsurance
}

#[tokio::test]
async fn test_registry_statistics() {
    let registry = CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        TrustPolicy::default(),
        RegistryConfig::default(),
    );

    let stats = registry.get_statistics().await;
    assert_eq!(stats.total_types, 0);
}

#[tokio::test]
async fn test_register_type_creates_hash() {
    let registry = CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        TrustPolicy::default(),
        RegistryConfig::default(),
    );

    let schema = json!({
        "type": "object",
        "properties": { "name": { "type": "string" } }
    });

    let state_proof = create_test_state_proof();
    let type_def = AssetTypeDefinition::new("TestType".to_string(), schema.clone(), state_proof);
    registry
        .register_type(type_def)
        .await
        .expect("test: register");

    let reg = registry
        .lookup_type("TestType")
        .await
        .expect("test: lookup");

    // Verify hash matches BLAKE3 of canonical schema JSON
    let expected_hash = hex::encode(
        blake3::hash(
            serde_json::to_string(&schema)
                .expect("test: json")
                .as_bytes(),
        )
        .as_bytes(),
    );
    assert_eq!(reg.type_hash, expected_hash);
    assert_eq!(reg.type_name, "TestType");
    assert_eq!(reg.version, "1.0.0");
}

#[tokio::test]
async fn test_register_duplicate_type_fails() {
    let registry = CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        TrustPolicy::default(),
        RegistryConfig::default(),
    );

    let schema = json!({ "type": "object" });
    let proof1 = create_test_state_proof();
    let type_def1 = AssetTypeDefinition::new("DupType".to_string(), schema.clone(), proof1);
    registry
        .register_type(type_def1)
        .await
        .expect("test: first register");

    let proof2 = create_test_state_proof();
    let type_def2 = AssetTypeDefinition::new("DupType".to_string(), schema, proof2);
    let result = registry.register_type(type_def2).await;
    assert!(result.is_err());
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("already registered"),
        "Error should mention already registered"
    );
}

#[tokio::test]
async fn test_lookup_type_by_name() {
    let registry = CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        TrustPolicy::default(),
        RegistryConfig::default(),
    );

    let schema = json!({ "type": "object", "description": "test" });
    let proof = create_test_state_proof();
    let type_def = AssetTypeDefinition::new("ByNameType".to_string(), schema, proof);
    registry
        .register_type(type_def)
        .await
        .expect("test: register");

    assert!(registry.lookup_type("ByNameType").await.is_some());
    assert!(registry.lookup_type("NonExistent").await.is_none());
}

#[tokio::test]
async fn test_lookup_type_by_hash() {
    let registry = CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        TrustPolicy::default(),
        RegistryConfig::default(),
    );

    let schema = json!({ "type": "object", "id": "hash-test" });
    let proof = create_test_state_proof();
    let type_def = AssetTypeDefinition::new("HashLookup".to_string(), schema.clone(), proof);
    registry
        .register_type(type_def)
        .await
        .expect("test: register");

    let expected_hash = hex::encode(
        blake3::hash(
            serde_json::to_string(&schema)
                .expect("test: json")
                .as_bytes(),
        )
        .as_bytes(),
    );

    let reg = registry
        .lookup_type_by_hash(&expected_hash)
        .await
        .expect("test: lookup by hash");
    assert_eq!(reg.type_name, "HashLookup");

    assert!(registry.lookup_type_by_hash("badhash").await.is_none());
}

#[tokio::test]
async fn test_list_type_registrations() {
    let registry = CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        TrustPolicy::default(),
        RegistryConfig::default(),
    );

    for name in &["Alpha", "Beta", "Gamma"] {
        let schema = json!({ "type": "object", "name": name });
        let proof = create_test_state_proof();
        let type_def = AssetTypeDefinition::new(name.to_string(), schema, proof);
        registry
            .register_type(type_def)
            .await
            .expect("test: register");
    }

    let all = registry.list_type_registrations().await;
    assert_eq!(all.len(), 3);
}
