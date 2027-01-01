// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Packages, as a node and the programs that use it speak of them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

const LONGEST_NAME: usize = 64;

/// One version of a package, as its publisher recorded it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub name: String,
    /// The node that published it.
    pub publisher: String,
    pub version: String,
    /// The asset that holds the files, a [`Bundle`](crate::bundle::Bundle).
    pub content_id: String,
    /// Bytes of that asset.
    pub size: u64,
    pub license: String,
    pub description: String,
    pub tags: Vec<String>,
    /// What it needs: `name`, of the same publisher, or `name@<node id>`, and which versions.
    pub dependencies: BTreeMap<String, String>,
}

impl Package {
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

/// A package that somebody wants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageWish {
    /// `name@<node id>`.
    pub reference: String,
    /// Which versions will do, like `^1.2`; `*` for any.
    pub range: String,
}
