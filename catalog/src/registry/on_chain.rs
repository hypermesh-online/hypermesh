// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Types as they stand on asset chains, this node's and its peers', and where
//! everything else that Catalog keeps there is read.
//!
//! The chain is the only store: the registry is filled from it at start, and
//! again whenever a chain has grown.

use anyhow::{Context, Result};
use blockmatrix::assets::core::{NetworkScope, NodeFingerprint};
use blockmatrix::assets::AssetRegistration;
use blockmatrix::blockchain::block::{BlockAssetEntry, StoragePointer};
use blockmatrix::blockchain::present::{author, Presents};
use hypermesh_lib::ContentHash;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::asset_type::AssetTypeDefinition;
use super::catalog_registry::{CatalogRegistry, PUBLISHER_MARK};
use super::publish::is_valid_name;
use crate::package;

/// The largest type definition a node writes or reads.
const MAX_DEFINITION_BYTES: usize = 64 * 1024;

/// What a chain entry says about one version of a type. Who published it and
/// when is in the entry's signed proof.
#[derive(Serialize, Deserialize)]
struct TypeRecord {
    name: String,
    version: String,
    schema: Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dependencies: Vec<ContentHash>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    license: Option<String>,
}

/// The entry for one version of a type; `genesis` is the type's own identity.
pub(super) fn entry_for(
    type_def: &AssetTypeDefinition,
    genesis: &AssetRegistration,
    registration: AssetRegistration,
) -> Result<BlockAssetEntry> {
    let record = TypeRecord {
        name: type_def.type_name.clone(),
        version: type_def.metadata.version.clone(),
        schema: type_def.schema.clone(),
        dependencies: type_def.dependencies.clone(),
        description: type_def.metadata.description.clone(),
        tags: type_def.metadata.tags.clone(),
        license: type_def.metadata.license.clone(),
    };
    let path = serde_json::to_string(&record).context("write the type definition")?;
    anyhow::ensure!(
        path.len() <= MAX_DEFINITION_BYTES,
        "the definition of '{}' takes {} bytes, more than the {MAX_DEFINITION_BYTES} allowed",
        type_def.type_name,
        path.len()
    );
    Ok(BlockAssetEntry::new_bound(
        genesis.content_hash,
        &type_def.state_proof,
        StoragePointer::Local { path },
        registration,
    ))
}

/// The version of a type that `entry` carries, or `None` if it carries none or
/// is not the asset it says it is.
fn read_version(entry: &BlockAssetEntry) -> Option<AssetTypeDefinition> {
    let StoragePointer::Local { path } = &entry.storage_pointer else {
        return None;
    };
    if path.len() > MAX_DEFINITION_BYTES {
        return None;
    }
    let record: TypeRecord = serde_json::from_str(path).ok()?;
    let mut definition =
        AssetTypeDefinition::new(record.name, record.schema, entry.state_proof.clone());
    if let NetworkScope::Private(publisher) = &entry.registration.network_scope {
        if hex::encode(publisher.0) != author(entry) || !is_valid_name(&definition.type_name) {
            return None;
        }
        definition = definition.published_by(NodeFingerprint(publisher.0));
    }
    if definition.asset_id.content_hash != entry.asset_hash {
        return None;
    }
    let written = entry.registration.creation_timestamp.into();
    definition.metadata.version = record.version;
    definition.metadata.description = record.description;
    definition.metadata.tags = record.tags;
    definition.metadata.license = record.license;
    definition.metadata.created_at = written;
    definition.metadata.updated_at = written;
    definition.metadata.version_count = u32::try_from(entry.asset_seq() + 1).unwrap_or(u32::MAX);
    definition.dependencies = record.dependencies;
    Some(definition)
}

impl CatalogRegistry {
    /// Read the types and packages on the node's chain, and those its peers
    /// presented, as far as they are new since the last time.
    pub async fn refresh(&self) -> Result<()> {
        let Some(chain) = &self.chain else {
            return Ok(());
        };
        let mut read_up_to = self.read_up_to.lock().await;
        for (asset, head) in chain.asset_heads(Presents::OwnAndReceived).await {
            if read_up_to.get(&asset) == Some(&head) {
                continue;
            }
            let own = chain.has_ever_seen_asset(&asset).await;
            for entry in &chain.asset_lineage(&asset).await.entries {
                let category = &entry.registration.category;
                if category.is_package() {
                    if let Some((version, package)) = package::read(entry) {
                        self.packages.write().await.add(version, package);
                    }
                    continue;
                }
                if !category.is_type_definition() {
                    break;
                }
                let Some(mut version) = read_version(entry) else {
                    continue;
                };
                if !own {
                    version.type_name =
                        format!("{}{PUBLISHER_MARK}{}", version.type_name, author(entry));
                }
                self.record(version).await?;
            }
            read_up_to.insert(asset, head);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests/on_chain.rs"]
mod tests;
