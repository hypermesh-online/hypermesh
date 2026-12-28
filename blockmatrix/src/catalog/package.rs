// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Packages as the daemon and Catalog speak of them.

use std::collections::BTreeMap;

use hypermesh_lib::ids::node_ids;
use serde::{Deserialize, Serialize};

const LONGEST_NAME: usize = 64;

/// `[packages]` in the node's configuration: whose packages may be installed here. It holds for
/// what a package needs as well.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PackagesConfig {
    /// Only packages of these nodes. None named: of any.
    #[serde(deserialize_with = "node_ids")]
    pub publishers: Vec<String>,
    /// None of these nodes, whatever else is said.
    #[serde(deserialize_with = "node_ids")]
    pub blocked: Vec<String>,
}

/// One version of a package, as its publisher recorded it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogPackage {
    pub name: String,
    /// The node that published it.
    pub publisher: String,
    pub version: String,
    /// The asset that holds the files.
    pub content_id: String,
    /// Bytes of that asset.
    pub size: u64,
    pub license: String,
    pub description: String,
    pub tags: Vec<String>,
    /// What it needs: `name`, of the same publisher, or `name@<node id>`, and which versions.
    pub dependencies: BTreeMap<String, String>,
}

impl CatalogPackage {
    /// `name@<node id>`: how every node calls it.
    pub fn reference(&self) -> String {
        format!("{}@{}", self.name, self.publisher)
    }
}

/// Whether a package can be called `name`, which becomes the name of a folder.
pub fn is_package_name(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric();
    name.len() <= LONGEST_NAME
        && name.starts_with(plain)
        && name.chars().all(|c| plain(c) || "._-".contains(c))
}

/// A package on its way out.
#[derive(Debug, Clone)]
pub struct PackageDraft {
    pub package: CatalogPackage,
    /// Its files, as they are stored.
    pub bundle: Vec<u8>,
    /// Hidden files of its folder, which stay at home.
    pub left_out: Vec<String>,
}

/// A package that somebody wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageWish {
    /// `name@<node id>`.
    pub reference: String,
    /// Which versions will do, like `^1.2`; `*` for any.
    pub range: String,
}
