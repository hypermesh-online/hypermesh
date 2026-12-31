// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Packages as the daemon and Catalog speak of them.

use hypermesh_lib::ids::node_ids;
pub use hypermesh_lib::package::{is_package_name, Package as CatalogPackage, PackageWish};
use serde::{Deserialize, Serialize};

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

/// A package on its way out.
#[derive(Debug, Clone)]
pub struct PackageDraft {
    pub package: CatalogPackage,
    /// Its files, as they are stored.
    pub bundle: Vec<u8>,
}
