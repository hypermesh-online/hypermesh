// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Key {
    #[serde(with = "crate::text_bytes")]
    key: Vec<u8>,
}

#[test]
fn bytes_are_short_in_text_and_lists_are_still_read() {
    let key = Key {
        key: (0..=255).collect(),
    };
    let json = serde_json::to_string(&key).expect("test: write");
    assert!(json.len() < 360, "{json}");
    assert_eq!(serde_json::from_str::<Key>(&json).expect("test: read"), key);

    let list = format!("{{\"key\":{:?}}}", key.key);
    assert_eq!(serde_json::from_str::<Key>(&list).expect("test: read"), key);
    for wrong in [
        r#"{"key":"not base64!"}"#,
        r#"{"key":[256]}"#,
        r#"{"key":7}"#,
    ] {
        assert!(serde_json::from_str::<Key>(wrong).is_err(), "{wrong}");
    }

    let yaml = serde_yaml::to_string(&key).expect("test: write");
    assert_eq!(serde_yaml::from_str::<Key>(&yaml).expect("test: read"), key);

    let binary = bincode::serialize(&key).expect("test: write");
    assert_eq!(binary.len(), 8 + 256);
    assert_eq!(
        bincode::deserialize::<Key>(&binary).expect("test: read"),
        key
    );
}
