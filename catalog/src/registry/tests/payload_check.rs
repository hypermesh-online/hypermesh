// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use serde_json::json;

#[test]
fn a_value_is_held_to_every_part_of_its_schema() {
    let schema = json!({
        "type": "object",
        "required": ["vin", "wheels"],
        "properties": {
            "vin": {"type": "string", "pattern": "^[A-Z0-9]{17}$"},
            "wheels": {"type": "integer", "minimum": 1, "maximum": 18},
            "fuel": {"enum": ["petrol", "electric"]}
        }
    });
    let good = json!({"vin": "1HGBH41JXMN109186", "wheels": 4, "fuel": "electric"});
    assert!(problems(&schema, &good).expect("test: check").is_empty());

    for (wrong, place) in [
        (json!({"vin": "1HGBH41JXMN109186"}), "/"),
        (json!({"vin": "short", "wheels": 4}), "/vin"),
        (json!({"vin": "1HGBH41JXMN109186", "wheels": 40}), "/wheels"),
        (
            json!({"vin": "1HGBH41JXMN109186", "wheels": 4, "fuel": "coal"}),
            "/fuel",
        ),
        (json!("not an object"), "/"),
    ] {
        let found = problems(&schema, &wrong).expect("test: check");
        assert!(
            found[0].starts_with(&format!("{place}: ")),
            "{wrong}: {found:?}"
        );
    }
}

#[test]
fn a_schema_cannot_reach_outside_itself() {
    for reference in ["file:///etc/hostname", "https://example.com/schema.json"] {
        assert!(compile(&json!({"$ref": reference})).is_err(), "{reference}");
    }
    assert!(compile(&json!({"type": "no such type"})).is_err());
    assert!(compile(&json!(true)).is_err());
}

#[test]
fn a_schema_that_refers_to_itself_is_answered() {
    let endless = json!({"$ref": "#"});
    let _ = problems(&endless, &json!({"a": 1}));
    let tree = json!({"type": "object", "additionalProperties": {"$ref": "#"}});
    assert!(problems(&tree, &json!({"a": {"b": {}}}))
        .expect("test: check")
        .is_empty());
    assert_eq!(
        problems(&tree, &json!({"a": {"b": 1}}))
            .expect("test: check")
            .len(),
        1
    );
}
