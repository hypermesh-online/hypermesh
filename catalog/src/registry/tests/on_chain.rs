// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::registry::test_support::Node;
use serde_json::json;

fn schema(field: &str) -> Value {
    json!({"type": "object", "required": [field]})
}

#[tokio::test]
async fn types_are_read_back_from_the_chain() {
    let node = Node::new();
    let registry = node.registry().await;
    let mut first = node.draft("Car", "1.0.0", schema("vin")).await;
    first.metadata.description = Some("a road vehicle".into());
    registry.publish(first).await.expect("test: publish");
    let mut second = node.draft("Car", "1.1.0", schema("wheels")).await;
    second.metadata.tags = vec!["transport".into()];
    second.add_dependency(ContentHash::from_bytes([7; 32]));
    registry.publish(second).await.expect("test: publish");

    let restarted = node.registry().await;
    let car = restarted.get_type_definition("Car").await;
    let car = car.expect("test: known after a restart");
    assert_eq!(car.metadata.version, "1.1.0");
    assert_eq!(car.metadata.version_count, 2);
    assert_eq!(car.metadata.tags, ["transport"]);
    assert_eq!(car.metadata.author.as_deref(), Some(node.id.as_str()));
    assert_eq!(car.dependencies, [ContentHash::from_bytes([7; 32])]);
    assert_eq!(restarted.list_type_registrations().await.len(), 2);

    // An older version is described as it was published.
    let hash = blake3::hash(schema("vin").to_string().as_bytes()).to_hex();
    let first = restarted.version(&hash).await.expect("test: by its hash");
    assert_eq!(
        first.metadata.description.as_deref(),
        Some("a road vehicle")
    );
    assert!(first.dependencies.is_empty() && first.metadata.tags.is_empty());
}

#[tokio::test]
async fn a_peers_type_is_known_by_its_publisher() {
    let (ours, theirs) = (Node::new(), Node::new());
    let their_registry = theirs.registry().await;
    let draft = theirs.draft("Car", "1.0.0", schema("vin")).await;
    let published = their_registry.publish(draft).await.expect("test: publish");
    let asset = published.asset_id.content_hash;
    let shown = theirs.chain.presentable_chain(&asset, &theirs.id).await;
    let shown = shown.expect("test: a published type is shown to peers");
    let accepted = ours.chain.accept_asset_chain(shown).await;
    accepted.expect("test: accept a peer's type");

    let registry = ours.registry().await;
    let full_name = format!("Car@{}", theirs.id);
    for name in ["Car", full_name.as_str()] {
        let found = registry.resolve(name).await.expect("test: known by name");
        assert_eq!(found.type_name, full_name);
    }

    // Our own type of that name comes first, and theirs stays reachable.
    let draft = ours.draft("Car", "3.0.0", schema("wheels")).await;
    registry.publish(draft).await.expect("test: publish ours");
    let plain = registry.resolve("Car").await.expect("test: ours");
    assert_eq!(plain.version, "3.0.0");
    let named = registry.resolve(&full_name).await.expect("test: theirs");
    assert_eq!(named.version, "1.0.0");
    let own_full_name = format!("Car@{}", ours.id);
    let named = registry.resolve(&own_full_name).await;
    assert_eq!(named.expect("test: ours in full").version, "3.0.0");
}

#[tokio::test]
async fn an_entry_that_is_not_the_type_it_names_is_passed_over() {
    let node = Node::new();
    let draft = node.draft("Car", "1.0.0", schema("vin")).await;
    let fingerprint = hex::decode(&node.id).expect("test: hex");
    let fingerprint = NodeFingerprint(fingerprint.try_into().expect("test: 32 bytes"));
    let car = draft.clone().published_by(fingerprint);
    let entry = |of: &AssetTypeDefinition, asset: &AssetRegistration| {
        entry_for(of, asset, asset.clone()).expect("test: entry")
    };
    assert!(read_version(&entry(&car, &car.asset_id)).is_some());

    let boat = node.draft("Boat", "1.0.0", schema("vin")).await;
    assert!(read_version(&entry(&boat, &car.asset_id)).is_none());
    let someone_else = draft.published_by(NodeFingerprint([9; 32]));
    let borrowed_name = entry(&someone_else, &someone_else.asset_id);
    assert!(read_version(&borrowed_name).is_none());
}

#[tokio::test]
async fn a_definition_has_a_size_limit() {
    let node = Node::new();
    let registry = node.registry().await;
    let long = json!({"type": "object", "description": "x".repeat(MAX_DEFINITION_BYTES)});
    let height = node.chain.get_height().await;
    let draft = node.draft("Car", "1.0.0", long).await;
    assert!(registry.publish(draft).await.is_err());
    assert_eq!(node.chain.get_height().await, height);
    assert!(registry.resolve("Car").await.is_none());
}
