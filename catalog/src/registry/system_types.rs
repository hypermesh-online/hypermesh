// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The types a node needs before it can register anything: its own hardware,
//! identity, names, messages and invites are assets of these types.

use anyhow::Result;
use blockmatrix::assets::StateProof;
use hypermesh_lib::SystemAssetKind;

use super::asset_type::AssetTypeDefinition;
use super::catalog_registry::CatalogRegistry;
use super::on_chain::entry_for;
use super::system_payload;
use super::version_write::per_version_registration;

/// Goes up when the schema of a system type changes.
const SYSTEM_TYPES_VERSION: &str = "1.0.0";

impl CatalogRegistry {
    /// Write the system types this node's chain does not hold yet, or holds
    /// with another schema, in one block. Returns how many that were.
    pub async fn install_system_types(&self, proof: &StateProof) -> Result<usize> {
        let chain = self
            .chain
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("system types need a chain"))?;
        let mut entries = Vec::new();
        for kind in SystemAssetKind::ALL {
            // Container, Economic and Blockchain have no definition yet.
            let Ok(definition) = system_payload::definition(kind) else {
                continue;
            };
            let name = kind.type_name().to_string();
            let known = self.own_definition(&name).await;
            if known.is_some_and(|known| known.schema == *definition.json_schema()) {
                continue;
            }
            let mut wanted =
                AssetTypeDefinition::new(name, definition.json_schema().clone(), proof.clone());
            wanted.metadata.version = SYSTEM_TYPES_VERSION.to_string();
            let genesis = &wanted.asset_id;
            let registration = per_version_registration(&wanted, genesis);
            entries.push(entry_for(&wanted, genesis, registration)?);
        }
        let written = entries.len();
        if written > 0 {
            let added = chain.add_block(entries).await;
            added.map_err(|e| anyhow::anyhow!("system types not written: {e}"))?;
            self.refresh().await?;
        }
        Ok(written)
    }
}

#[cfg(test)]
#[path = "tests/system_types.rs"]
mod tests;
