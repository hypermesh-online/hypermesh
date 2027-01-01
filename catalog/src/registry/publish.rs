// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Publishing a type under this node's name, and holding values to a type.

use blockmatrix::assets::core::NodeFingerprint;
use hypermesh_lib::SystemAssetKind;
use semver::Version;
use serde_json::Value;

use super::asset_type::AssetTypeDefinition;
use super::catalog_registry::{CatalogRegistry, TypeRegistration};
use super::payload_check;

/// The longest name a type can have.
const MAX_NAME_LEN: usize = 128;

/// Why a type was not published, or a value not accepted.
#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    /// The request cannot be met as it stands; the text says what is wrong.
    #[error("{0}")]
    Refused(String),
    /// The request was fine and the registry or the chain failed.
    #[error("{0:#}")]
    Failed(#[from] anyhow::Error),
}

impl CatalogRegistry {
    /// Publish `definition` as a type of the node that its state proof names:
    /// the first version of a new type, or a newer version of one it has. The
    /// newest version, given again, is left as it is.
    pub async fn publish(
        &self,
        definition: AssetTypeDefinition,
    ) -> Result<AssetTypeDefinition, CatalogError> {
        let refused = |why: String| Err(CatalogError::Refused(why));
        let name = definition.type_name.clone();
        if !is_valid_name(&name) {
            return refused(format!(
                "'{name}' cannot be a type's name: use letters, digits, '.', '_', '-' and '/', \
                 at most {MAX_NAME_LEN}"
            ));
        }
        if is_system_type(&name) {
            return refused(format!("'{name}' is a system type"));
        }
        let version = match Version::parse(&definition.metadata.version) {
            Ok(version) => version,
            Err(e) => return refused(format!("the version must look like 1.0.0: {e}")),
        };
        if let Err(e) = payload_check::compile(&definition.schema) {
            return refused(format!("{e:#}"));
        }
        let publisher = &definition.state_proof.stake_proof.stake_holder_id;
        let Some(node) = node_fingerprint(publisher) else {
            return refused("the state proof names no node".to_string());
        };

        let _one_at_a_time = self.registering.lock().await;
        let newest = self.own_definition(&name).await;
        if let Some(newest) = newest {
            if newest.says_the_same_as(&definition) {
                return Ok(newest);
            }
            let current = &newest.metadata.version;
            if Version::parse(current).is_ok_and(|current| version <= current) {
                return refused(format!(
                    "'{name}' is at {current} already; a new version needs a higher number"
                ));
            }
        }
        self.register_in_turn(definition.published_by(node)).await?;
        let published = self.own_definition(&name).await;
        published.ok_or_else(|| anyhow::anyhow!("'{name}' was written but not recorded").into())
    }

    /// The type `reference` stands for: a name, `name@<node id>`, or the hash of
    /// a schema, which also finds older versions.
    pub async fn resolve(&self, reference: &str) -> Option<TypeRegistration> {
        match self.lookup_type(reference).await {
            Some(newest) => Some(newest),
            None => self.lookup_type_by_hash(reference).await,
        }
    }

    /// Check that `value` is one of the type `reference` stands for, and return
    /// the version of the type it was held to.
    pub async fn check(
        &self,
        reference: &str,
        value: &Value,
    ) -> Result<TypeRegistration, CatalogError> {
        let known = self.resolve(reference).await;
        let held_to = known.ok_or_else(|| {
            CatalogError::Refused(format!("no type '{reference}' is known to this node"))
        })?;
        let problems = payload_check::problems(&held_to.schema, value)?;
        if problems.is_empty() {
            return Ok(held_to);
        }
        Err(CatalogError::Refused(format!(
            "not a valid '{}' {}: {}",
            held_to.type_name,
            held_to.version,
            problems.join("; ")
        )))
    }
}

/// Whether a type can be called `name`. The mark between a name and its
/// publisher is not allowed in one.
pub(super) fn is_valid_name(name: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || "._-/".contains(c);
    !name.is_empty() && name.len() <= MAX_NAME_LEN && name.chars().all(allowed)
}

fn is_system_type(name: &str) -> bool {
    SystemAssetKind::ALL
        .iter()
        .any(|kind| kind.type_name().eq_ignore_ascii_case(name))
}

fn node_fingerprint(node_id: &str) -> Option<NodeFingerprint> {
    let bytes = hex::decode(node_id).ok()?;
    Some(NodeFingerprint(bytes.try_into().ok()?))
}

#[cfg(test)]
#[path = "tests/publish.rs"]
mod tests;
