// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::registry::asset_type::AssetTypeDefinition;
use crate::registry::{CatalogRegistry, RegistryConfig, TrustPolicy};
use hypermesh_lib::PrivacyMode;
use serde_json::json;

/// Permissive policy so tests can register typedefs without
/// constructing real Proof-of-State proofs.
fn relaxed_policy() -> TrustPolicy {
    TrustPolicy {
        require_state_proof: false,
        ..TrustPolicy::default()
    }
}

fn relaxed_state_proof() -> blockmatrix::assets::StateProof {
    CatalogRegistry::builtin_state_proof()
}

/// Register `name` with the given schema + dependency list and
/// return its canonical content hash.
async fn register_named(
    registry: &CatalogRegistry,
    name: &str,
    schema: serde_json::Value,
    dependencies: Vec<ContentHash>,
) -> ContentHash {
    let mut type_def =
        AssetTypeDefinition::new(name.to_string(), schema.clone(), relaxed_state_proof());
    for d in dependencies {
        type_def.add_dependency(d);
    }
    registry
        .register_type(type_def)
        .await
        .expect("test: register typedef");
    let hex_str = hex::encode(
        blake3::hash(
            serde_json::to_string(&schema)
                .expect("test: schema serialization")
                .as_bytes(),
        )
        .as_bytes(),
    );
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&hex::decode(&hex_str).expect("test: hex decode"));
    ContentHash::from_bytes(bytes)
}

fn new_registry() -> Arc<CatalogRegistry> {
    Arc::new(CatalogRegistry::new(
        PrivacyMode::PUBLIC,
        relaxed_policy(),
        RegistryConfig::default(),
    ))
}

#[tokio::test]
async fn test_adapter_resolves_real_graph() {
    // A -> B -> C registered through the real registry; the
    // adapter must surface direct = [B], transitive = [C], no
    // missing, all depths correct.
    let registry = new_registry();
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

    let adapter = CatalogRegistryAdapter::new(registry);
    let graph = adapter
        .resolve_dependencies(&a)
        .await
        .expect("test: resolve through adapter");

    assert_eq!(graph.direct.len(), 1, "exactly one direct dep");
    assert_eq!(graph.direct[0].name, "B");
    assert_eq!(graph.direct[0].type_hash, b);
    assert_eq!(graph.direct[0].depth, 1);

    assert_eq!(graph.transitive.len(), 1, "C is transitive");
    assert_eq!(graph.transitive[0].name, "C");
    assert_eq!(graph.transitive[0].type_hash, c);
    assert_eq!(graph.transitive[0].depth, 2);

    assert!(graph.missing.is_empty(), "no missing deps");
}

#[tokio::test]
async fn test_adapter_resolves_missing_root_honestly() {
    let registry = new_registry();
    let adapter = CatalogRegistryAdapter::new(registry);
    let phantom = ContentHash::from_bytes(*blake3::hash(b"phantom-root").as_bytes());
    let graph = adapter
        .resolve_dependencies(&phantom)
        .await
        .expect("test: resolve unknown root");
    assert!(graph.direct.is_empty());
    assert!(graph.transitive.is_empty());
    assert_eq!(graph.missing, vec![phantom]);
}

#[tokio::test]
async fn test_adapter_resolves_missing_dep_surfaces_in_missing() {
    let registry = new_registry();
    let phantom = ContentHash::from_bytes(*blake3::hash(b"phantom-dep").as_bytes());
    let a = register_named(
        &registry,
        "A",
        json!({"type": "object", "id": "a-missing-dep"}),
        vec![phantom],
    )
    .await;

    let adapter = CatalogRegistryAdapter::new(registry);
    let graph = adapter
        .resolve_dependencies(&a)
        .await
        .expect("test: resolve through adapter");
    assert!(graph.direct.is_empty(), "phantom is missing, not direct");
    assert_eq!(graph.missing, vec![phantom]);
}

#[tokio::test]
async fn test_adapter_lookup_by_name() {
    let registry = new_registry();
    let b_hash = register_named(
        &registry,
        "B",
        json!({"type": "object", "id": "b-lk"}),
        vec![],
    )
    .await;

    let adapter = CatalogRegistryAdapter::new(registry);
    let info = adapter
        .lookup_by_name("B")
        .await
        .expect("test: lookup_by_name")
        .expect("test: B registered");

    assert_eq!(info.type_name, "B");
    assert_eq!(info.type_hash, b_hash);
    assert_eq!(info.version, "1.0.0");
}

#[tokio::test]
async fn test_adapter_lookup_by_name_unknown_returns_none() {
    let registry = new_registry();
    let adapter = CatalogRegistryAdapter::new(registry);
    let info = adapter
        .lookup_by_name("Nonexistent")
        .await
        .expect("test: lookup_by_name");
    assert!(info.is_none(), "unknown name must return None");
}

#[tokio::test]
async fn test_adapter_search_local_returns_matches_with_hash() {
    let registry = new_registry();
    register_named(
        &registry,
        "Message",
        json!({"type": "object", "id": "msg"}),
        vec![],
    )
    .await;
    register_named(
        &registry,
        "Invitation",
        json!({"type": "object", "id": "inv"}),
        vec![],
    )
    .await;
    register_named(
        &registry,
        "Document",
        json!({"type": "object", "id": "doc"}),
        vec![],
    )
    .await;

    let adapter = CatalogRegistryAdapter::new(registry);
    let results = adapter
        .search_local("Mess", 10)
        .await
        .expect("test: search_local");
    assert_eq!(results.len(), 1, "exactly one prefix match");
    assert_eq!(results[0].type_name, "Message");
    // Hash must be the canonical BLAKE3 of the schema bytes.
    let expected_hash = blake3::hash(
        serde_json::to_string(&json!({"type": "object", "id": "msg"}))
            .expect("test: schema serialization")
            .as_bytes(),
    );
    assert_eq!(results[0].type_hash.as_bytes(), expected_hash.as_bytes());
}

#[tokio::test]
async fn test_adapter_search_local_no_matches_returns_empty() {
    let registry = new_registry();
    register_named(
        &registry,
        "Message",
        json!({"type": "object", "id": "msg2"}),
        vec![],
    )
    .await;
    let adapter = CatalogRegistryAdapter::new(registry);
    let results = adapter
        .search_local("ZZZ-no-match", 10)
        .await
        .expect("test: search_local");
    assert!(results.is_empty(), "no matches must be honest empty");
}

#[tokio::test]
async fn test_wire_catalog_registry_factory() {
    // Confirm the public factory returns a usable trait object.
    let registry = new_registry();
    let _hash = register_named(&registry, "X", json!({"type": "object", "id": "x"}), vec![]).await;
    let provider = wire_catalog_registry(registry);
    // Trait method through Arc<dyn ...>
    let info = provider
        .lookup_by_name("X")
        .await
        .expect("test: provider lookup")
        .expect("test: X registered");
    assert_eq!(info.type_name, "X");
}
