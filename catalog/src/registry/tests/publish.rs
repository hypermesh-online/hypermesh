// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use crate::registry::test_support::Node;
use serde_json::json;

fn refusal<T: std::fmt::Debug>(result: Result<T, CatalogError>) -> String {
    match result.expect_err("test: a refusal") {
        CatalogError::Refused(why) => why,
        CatalogError::Failed(e) => panic!("test: failed instead of refusing: {e:#}"),
    }
}

#[tokio::test]
async fn what_cannot_be_a_type_is_refused() {
    let node = Node::new();
    let registry = node.registry().await;
    let object = json!({"type": "object"});
    for (name, version, schema, why) in [
        ("", "1.0.0", object.clone(), "cannot be a type's name"),
        ("a b", "1.0.0", object.clone(), "cannot be a type's name"),
        ("Car@me", "1.0.0", object.clone(), "cannot be a type's name"),
        ("cpu", "1.0.0", object.clone(), "is a system type"),
        ("Car", "one", object, "must look like 1.0.0"),
        (
            "Car",
            "1.0.0",
            json!({"type": "wheel"}),
            "not a usable JSON Schema",
        ),
    ] {
        let said = refusal(
            registry
                .publish(node.draft(name, version, schema).await)
                .await,
        );
        assert!(said.contains(why), "{name} {version}: {said}");
    }
    assert!(registry.list_types().await.expect("test: list").is_empty());
}

#[tokio::test]
async fn versions_only_go_up() {
    let node = Node::new();
    let registry = node.registry().await;
    let schema = |field: &str| json!({"type": "object", "required": [field]});
    for (version, field, accepted) in [
        ("1.0.0", "vin", true),
        ("1.0.0", "wheels", false),
        ("0.9.0", "wheels", false),
        ("1.1.0", "wheels", true),
    ] {
        let draft = node.draft("Car", version, schema(field)).await;
        assert_eq!(registry.publish(draft).await.is_ok(), accepted, "{version}");
    }

    // The name means the newest version; a hash still finds the one it is of.
    let newest = registry.resolve("Car").await.expect("test: by name");
    assert_eq!(newest.version, "1.1.0");
    let first = blake3::hash(schema("vin").to_string().as_bytes()).to_hex();
    let first = registry.resolve(&first).await.expect("test: by hash");
    assert_eq!(first.version, "1.0.0");
    assert_eq!(first.schema, schema("vin"));
}

#[tokio::test]
async fn a_value_must_fit_the_type_it_claims() {
    let node = Node::new();
    let registry = node.registry().await;
    let schema = json!({"type": "object", "required": ["vin"]});
    let draft = node.draft("Car", "1.0.0", schema).await;
    registry.publish(draft).await.expect("test: publish");

    let car = json!({"vin": "1HGBH41JXMN109186"});
    let held_to = registry.check("Car", &car).await.expect("test: fits");
    assert_eq!(held_to.type_name, "Car");
    let said = refusal(registry.check("Car", &json!({"wheels": 4})).await);
    assert!(
        said.contains("not a valid 'Car' 1.0.0") && said.contains("vin"),
        "{said}"
    );
    let said = refusal(registry.check("Boat", &car).await);
    assert!(said.contains("no type 'Boat' is known"), "{said}");
}
