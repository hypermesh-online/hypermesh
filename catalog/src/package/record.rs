// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Package versions as they stand on asset chains, this node's and its peers'.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use blockmatrix::assets::core::{AssetCategory, AssetData, NetworkScope, NodeFingerprint};
use blockmatrix::assets::AssetRegistration;
use blockmatrix::blockchain::block::{BlockAssetEntry, StoragePointer};
use blockmatrix::blockchain::present::author;
use blockmatrix::catalog::package::{is_package_name, CatalogPackage};
use blockmatrix::StateProof;
use hypermesh_lib::ids::is_hash;
use semver::Version;
use serde::{Deserialize, Serialize};

const LARGEST_RECORD: usize = 64 * 1024;

/// The packages a node knows, by publisher and name.
#[derive(Debug, Default)]
pub struct Packages {
    known: BTreeMap<PackageId, BTreeMap<Version, CatalogPackage>>,
}

/// Which package: its name and the node that publishes it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct PackageId {
    pub(super) name: String,
    pub(super) publisher: String,
}

impl PackageId {
    /// Read `name@<node id>`, or the name alone for one of `publisher`.
    pub(super) fn parse(reference: &str, publisher: &str) -> Option<Self> {
        let (name, node) = reference.split_once('@').unwrap_or((reference, publisher));
        (is_package_name(name) && is_hash(node)).then(|| Self {
            name: name.to_string(),
            publisher: node.to_string(),
        })
    }

    pub(super) fn of(package: &CatalogPackage) -> Self {
        Self {
            name: package.name.clone(),
            publisher: package.publisher.clone(),
        }
    }
}

impl std::fmt::Display for PackageId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let node = hypermesh_lib::shorten(&self.publisher, 8);
        write!(f, "{}@{node}", self.name)
    }
}

impl Packages {
    /// Take in a version. What a version is cannot change: the first entry stays.
    pub(crate) fn add(&mut self, version: Version, package: CatalogPackage) {
        let versions = self.known.entry(PackageId::of(&package)).or_default();
        versions.entry(version).or_insert(package);
    }

    pub(super) fn versions(&self, id: &PackageId) -> Option<&BTreeMap<Version, CatalogPackage>> {
        self.known.get(id)
    }

    /// Every version of every package, the newest of each first.
    pub(crate) fn all(&self) -> impl Iterator<Item = &CatalogPackage> {
        self.known
            .values()
            .flat_map(|versions| versions.values().rev())
    }
}

/// What a chain entry says about one version. Who published it is in the entry's signed proof.
#[derive(Serialize, Deserialize)]
struct PackageRecord {
    name: String,
    version: String,
    content: String,
    size: u64,
    license: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    dependencies: BTreeMap<String, String>,
}

/// A package is one asset however many versions it has: its identity is its name and publisher.
fn identity(name: &str, publisher: &NodeFingerprint) -> AssetRegistration {
    registration(name, b"catalog_package", b"{}", publisher)
}

fn registration(
    name: &str,
    definition: &[u8],
    metadata: &[u8],
    publisher: &NodeFingerprint,
) -> AssetRegistration {
    let data = AssetData {
        config: name.as_bytes().to_vec(),
        definition: definition.to_vec(),
        metadata: metadata.to_vec(),
    };
    let scope = NetworkScope::Private(NodeFingerprint(publisher.0));
    AssetRegistration::from_asset_data(&data, scope, AssetCategory::package())
}

/// The entry that records `package`; `is_first` if its name has no chain yet.
pub(super) fn entry_for(
    package: &CatalogPackage,
    is_first: bool,
    proof: &StateProof,
) -> Result<BlockAssetEntry> {
    let publisher = NodeFingerprint(node_id(&package.publisher).context("no node's id")?);
    let own = identity(&package.name, &publisher);
    let record = PackageRecord {
        name: package.name.clone(),
        version: package.version.clone(),
        content: package.content_id.clone(),
        size: package.size,
        license: package.license.clone(),
        description: package.description.clone(),
        tags: package.tags.clone(),
        dependencies: package.dependencies.clone(),
    };
    let path = serde_json::to_string(&record).context("write the package's record")?;
    anyhow::ensure!(
        path.len() <= LARGEST_RECORD,
        "description, tags and dependencies take {} bytes, more than the {LARGEST_RECORD} allowed",
        path.len()
    );
    let of_version = if is_first {
        own.clone()
    } else {
        let (content, version) = (package.content_id.as_bytes(), package.version.as_bytes());
        registration(&package.name, content, version, &publisher)
    };
    let pointer = StoragePointer::Local { path };
    Ok(BlockAssetEntry::new_bound(
        own.content_hash,
        proof,
        pointer,
        of_version,
    ))
}

/// The version that `entry` records, or `None` if it records none or is not what it says it is.
pub(crate) fn read(entry: &BlockAssetEntry) -> Option<(Version, CatalogPackage)> {
    let StoragePointer::Local { path } = &entry.storage_pointer else {
        return None;
    };
    let NetworkScope::Private(publisher) = &entry.registration.network_scope else {
        return None;
    };
    if path.len() > LARGEST_RECORD || hex::encode(publisher.0) != author(entry) {
        return None;
    }
    let record: PackageRecord = serde_json::from_str(path).ok()?;
    let own = identity(&record.name, publisher);
    if !is_package_name(&record.name)
        || own.content_hash != entry.asset_hash
        || !is_hash(&record.content)
    {
        return None;
    }
    let package = CatalogPackage {
        name: record.name,
        publisher: hex::encode(publisher.0),
        version: record.version,
        content_id: record.content,
        size: record.size,
        license: record.license,
        description: record.description,
        tags: record.tags,
        dependencies: record.dependencies,
    };
    Some((Version::parse(&package.version).ok()?, package))
}

fn node_id(text: &str) -> Option<[u8; 32]> {
    hex::decode(text).ok()?.try_into().ok()
}

#[cfg(test)]
#[path = "tests/record.rs"]
mod tests;
