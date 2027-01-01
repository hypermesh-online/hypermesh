// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The written form of the ids of nodes and assets.

use serde::{Deserialize, Deserializer};

/// Whether `text` can be a node's id or a public asset's: a BLAKE3 hash in small hex letters.
pub fn is_hash(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Read a list of node ids in a configuration, and say which one is none.
pub fn node_ids<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<String>, D::Error> {
    let ids = Vec::<String>::deserialize(from)?;
    match ids.iter().find(|id| !is_hash(id)) {
        Some(other) => Err(serde::de::Error::custom(format!(
            "'{other}' is not a node id: 64 characters, as `hypermesh status` shows them"
        ))),
        None => Ok(ids),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_ids_are_read() {
        let (good, bad) = ("0a".repeat(32), "0A".repeat(32));
        for other in [&bad, "", &good[1..], &"0g".repeat(32), &"é".repeat(32)] {
            assert!(!is_hash(other), "{other}");
        }
        let read = |ids: &[&str]| node_ids(serde_json::json!(ids));
        assert_eq!(read(&[&good]).expect("test: an id"), vec![good.clone()]);
        let said = read(&[&good, "bob"]).expect_err("test: a name");
        assert!(said.to_string().starts_with("'bob' is not a node id"));
    }
}
