// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::registry::asset_type::AssetTypeDefinition;
use crate::registry::{RegistryConfig, TrustPolicy};
use blockmatrix::assets::StateProof;
use blockmatrix::proof_of_state::proof_of_state_integration::{
    SpaceProof, StakeProof, TimeProof, WorkProof,
};
use hypermesh_lib::PrivacyMode;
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

/// Permissive trust policy for dependency-resolution tests so we can wire
/// up arbitrary registered typedefs without constructing real proofs.
fn relaxed_policy() -> TrustPolicy {
    TrustPolicy {
        require_state_proof: false,
        ..TrustPolicy::default()
    }
}

/// Register `name` with the given schema and return its computed
/// canonical [`ContentHash`].
async fn register_named(
    registry: &CatalogRegistry,
    name: &str,
    schema: serde_json::Value,
    dependencies: Vec<ContentHash>,
) -> ContentHash {
    let mut type_def =
        AssetTypeDefinition::new(name.to_string(), schema.clone(), create_test_state_proof());
    for d in dependencies {
        type_def.add_dependency(d);
    }
    registry
        .register_type(type_def)
        .await
        .expect("test: register");
    let hex_str = hex::encode(
        blake3::hash(
            serde_json::to_string(&schema)
                .expect("test: json")
                .as_bytes(),
        )
        .as_bytes(),
    );
    let mut bytes = [0u8; 32];
    let decoded = hex::decode(&hex_str).expect("test: hex decode");
    bytes.copy_from_slice(&decoded);
    ContentHash::from_bytes(bytes)
}

#[tokio::test]
async fn test_resolve_dependencies_empty() {
    let registry = CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        relaxed_policy(),
        RegistryConfig::default(),
    );

    let root = register_named(&registry, "Solo", json!({"type": "object"}), vec![]).await;
    let graph = registry.resolve_dependencies(&root).await.expect("resolve");
    assert!(graph.direct.is_empty());
    assert!(graph.transitive.is_empty());
    assert!(graph.missing.is_empty());
}

#[tokio::test]
async fn test_resolve_dependencies_direct() {
    let registry = CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        relaxed_policy(),
        RegistryConfig::default(),
    );

    // B is a leaf, A depends on B.
    let b_hash = register_named(&registry, "B", json!({"type": "object", "id": "b"}), vec![]).await;
    let a_hash = register_named(
        &registry,
        "A",
        json!({"type": "object", "id": "a"}),
        vec![b_hash],
    )
    .await;

    let graph = registry
        .resolve_dependencies(&a_hash)
        .await
        .expect("resolve");
    assert_eq!(graph.direct.len(), 1, "exactly one direct dep");
    assert_eq!(graph.direct[0].name, "B");
    assert_eq!(graph.direct[0].type_hash, b_hash);
    assert_eq!(graph.direct[0].depth, 1);
    assert!(graph.transitive.is_empty());
    assert!(graph.missing.is_empty());
}

#[tokio::test]
async fn test_resolve_dependencies_transitive() {
    let registry = CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        relaxed_policy(),
        RegistryConfig::default(),
    );

    // C leaf, B → C, A → B.
    let c = register_named(&registry, "C", json!({"type": "object", "id": "c"}), vec![]).await;
    let b = register_named(
        &registry,
        "B",
        json!({"type": "object", "id": "b"}),
        vec![c],
    )
    .await;
    let a = register_named(
        &registry,
        "A",
        json!({"type": "object", "id": "a"}),
        vec![b],
    )
    .await;

    let graph = registry.resolve_dependencies(&a).await.expect("resolve");
    assert_eq!(graph.direct.len(), 1);
    assert_eq!(graph.direct[0].name, "B");
    assert_eq!(graph.direct[0].depth, 1);
    assert_eq!(graph.transitive.len(), 1, "C is transitive");
    assert_eq!(graph.transitive[0].name, "C");
    assert_eq!(graph.transitive[0].depth, 2);
    assert!(graph.missing.is_empty());
}

#[tokio::test]
async fn test_resolve_dependencies_missing() {
    let registry = CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        relaxed_policy(),
        RegistryConfig::default(),
    );

    // A declares a dep on a hash that does NOT exist in the registry.
    let phantom = ContentHash::from_bytes(*blake3::hash(b"phantom").as_bytes());
    let a = register_named(
        &registry,
        "A",
        json!({"type": "object", "id": "a"}),
        vec![phantom],
    )
    .await;

    let graph = registry.resolve_dependencies(&a).await.expect("resolve");
    assert!(
        graph.direct.is_empty(),
        "phantom resolved → missing, not direct"
    );
    assert_eq!(graph.missing.len(), 1);
    assert_eq!(graph.missing[0], phantom);
}

#[tokio::test]
async fn test_resolve_dependencies_root_missing() {
    let registry = CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        relaxed_policy(),
        RegistryConfig::default(),
    );

    let nonexistent = ContentHash::from_bytes(*blake3::hash(b"unknown-root").as_bytes());
    let graph = registry
        .resolve_dependencies(&nonexistent)
        .await
        .expect("resolve");
    assert!(graph.direct.is_empty());
    assert!(graph.transitive.is_empty());
    assert_eq!(graph.missing, vec![nonexistent]);
}

#[tokio::test]
async fn test_resolve_dependencies_cycle() {
    let registry = CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        relaxed_policy(),
        RegistryConfig::default(),
    );

    // Register B first with NO deps (its canonical hash is fixed by schema).
    let b = register_named(&registry, "B", json!({"type": "object", "id": "b"}), vec![]).await;
    // Register A → B.
    let a = register_named(
        &registry,
        "A",
        json!({"type": "object", "id": "a"}),
        vec![b],
    )
    .await;
    // Mutate B's stored definition so B → A (introduce the cycle).
    // We do this directly on the versions map because the public
    // API does not support replacing a registered definition.
    {
        let mut versions = registry.versions.write().await;
        let b_def = versions.get_mut(&hex::encode(b.as_bytes()));
        let b_def = b_def.expect("B registered");
        b_def.add_dependency(a);
    }

    // Now A → B → A. BFS must terminate.
    let graph = registry.resolve_dependencies(&a).await.expect("resolve");
    // Direct: B. Transitive: nothing (A is the root, already visited).
    assert_eq!(graph.direct.len(), 1);
    assert_eq!(graph.direct[0].name, "B");
    assert!(
        graph.transitive.is_empty(),
        "A reaches itself via B → A but is already visited; expected empty transitive, got {:?}",
        graph.transitive
    );
    assert!(graph.missing.is_empty());
}

#[tokio::test]
async fn test_resolve_dependencies_disabled() {
    let cfg = RegistryConfig {
        enable_dependency_resolution: false,
        ..Default::default()
    };
    let registry = CatalogRegistry::new(PrivacyMode::PUBLIC, relaxed_policy(), cfg);

    let b = register_named(&registry, "B", json!({"type": "object", "id": "b"}), vec![]).await;
    let a = register_named(
        &registry,
        "A",
        json!({"type": "object", "id": "a"}),
        vec![b],
    )
    .await;
    let graph = registry.resolve_dependencies(&a).await.expect("resolve");
    assert!(graph.direct.is_empty());
    assert!(graph.transitive.is_empty());
    assert!(graph.missing.is_empty());
}

#[tokio::test]
async fn test_resolve_dependencies_embedded_ref_via_scanner() {
    let registry = CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        relaxed_policy(),
        RegistryConfig::default(),
    );

    // Register a leaf typedef, then a parent whose schema body EMBEDS the
    // leaf's hex hash (without declaring it via `dependencies`).
    let leaf_schema = json!({"type": "object", "id": "leaf-emb"});
    let leaf_hash = register_named(&registry, "Leaf", leaf_schema, vec![]).await;
    let leaf_hex = hex::encode(leaf_hash.as_bytes());

    let parent_schema = json!({
        "type": "object",
        "linked": format!("typedef://{}", leaf_hex)
    });
    let parent_hash = register_named(&registry, "Parent", parent_schema, vec![]).await;

    let graph = registry
        .resolve_dependencies(&parent_hash)
        .await
        .expect("resolve");
    assert_eq!(
        graph.direct.len(),
        1,
        "embedded ref must surface as a direct dep"
    );
    assert_eq!(graph.direct[0].type_hash, leaf_hash);
    assert_eq!(graph.direct[0].name, "Leaf");
    assert!(graph.transitive.is_empty());
    assert!(graph.missing.is_empty());
}
