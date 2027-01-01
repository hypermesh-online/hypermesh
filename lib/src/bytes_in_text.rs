// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Bytes in formats that are text, such as JSON, as Base64: for keys and signatures, which every
//! entry of a chain carries. A list of numbers takes 2.7 times as much. Formats of bytes are as ever.
//!
//! For `#[serde(with = "crate::bytes_in_text")]`.

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::de::{Error, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

pub fn serialize<S: Serializer>(bytes: &Vec<u8>, to: S) -> Result<S::Ok, S::Error> {
    if to.is_human_readable() {
        to.serialize_str(&STANDARD.encode(bytes))
    } else {
        bytes.serialize(to)
    }
}

/// Reads lists of numbers too, which is how nodes wrote them before the first release.
pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
    if from.is_human_readable() {
        from.deserialize_any(TextOrList)
    } else {
        Vec::deserialize(from)
    }
}

struct TextOrList;

impl<'de> Visitor<'de> for TextOrList {
    type Value = Vec<u8>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bytes as Base64")
    }

    fn visit_str<E: Error>(self, text: &str) -> Result<Vec<u8>, E> {
        STANDARD.decode(text).map_err(E::custom)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Vec<u8>, A::Error> {
        let mut bytes = Vec::new();
        while let Some(byte) = list.next_element()? {
            bytes.push(byte);
        }
        Ok(bytes)
    }
}

#[cfg(test)]
#[path = "tests/bytes_in_text.rs"]
mod tests;
