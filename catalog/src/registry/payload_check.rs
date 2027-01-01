// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Whether a value fits a type's JSON Schema.
//!
//! Schemas come from other nodes too, so one can neither make this node load a
//! file or an address, nor use a pattern that takes exponential time.

use anyhow::{anyhow, Result};
use jsonschema::{PatternOptions, Validator};
use serde_json::Value;

/// How many problems are reported for one value.
const MAX_PROBLEMS: usize = 5;

/// Prepare `schema` for use, or say why it cannot be one.
pub(crate) fn compile(schema: &Value) -> Result<Validator> {
    anyhow::ensure!(schema.is_object(), "a schema must be a JSON object");
    jsonschema::options()
        .offline()
        .with_pattern_options(PatternOptions::regex())
        .build(schema)
        .map_err(|e| anyhow!("not a usable JSON Schema: {e}"))
}

/// What keeps `value` from fitting `schema`; empty if it fits.
pub(crate) fn problems(schema: &Value, value: &Value) -> Result<Vec<String>> {
    let validator = compile(schema)?;
    let describe = |e: jsonschema::ValidationError<'_>| {
        let place = e.instance_path().to_string();
        let place = if place.is_empty() { "/" } else { &place };
        format!("{place}: {e}")
    };
    Ok(validator
        .iter_errors(value)
        .take(MAX_PROBLEMS)
        .map(describe)
        .collect())
}

#[cfg(test)]
#[path = "tests/payload_check.rs"]
mod tests;
