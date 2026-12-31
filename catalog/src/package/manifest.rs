// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What a publisher writes about a package, and the files that go with it.
//!
//! ```toml
//! [package]
//! name = "app"
//! version = "1.0.0"
//! license = "MIT"
//! description = "Counts things"     # optional
//! tags = ["counter"]                # optional
//!
//! [dependencies]                    # optional
//! tool = "^1.0"                     # a package of the same publisher
//! "lib@<node id>" = ">=2, <4"       # one of another
//! ```

use std::collections::BTreeMap;

use blockmatrix::catalog::package::{is_package_name, CatalogPackage, PackageDraft};
use hypermesh_lib::bundle::Bundle;
use hypermesh_lib::ids::is_hash;
use semver::{Version, VersionReq};
use serde::Deserialize;

use super::{secrets, MANIFEST};
use crate::registry::CatalogError;

const LONGEST_DESCRIPTION: usize = 2000;
const MOST_DEPENDENCIES: usize = 200;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    package: Head,
    #[serde(default)]
    dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Head {
    name: String,
    version: String,
    license: String,
    description: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
}

fn refused(why: impl Into<String>) -> CatalogError {
    CatalogError::Refused(why.into())
}

/// Read the package in `bundle` as `publisher` would publish it. Hidden files do not belong in one,
/// and a file with something secret in it is refused unless the caller has looked and says so.
pub(super) fn read(
    bundle: Vec<u8>,
    publisher: &str,
    allow_secrets: bool,
) -> Result<PackageDraft, CatalogError> {
    let files = Bundle::from_bytes(&bundle).map_err(|e| refused(format!("{e:#}")))?;
    let manifest = files.files().get(MANIFEST);
    let manifest = manifest.ok_or_else(|| refused(format!("no package: it has no {MANIFEST}")))?;
    let text = std::str::from_utf8(&manifest.content);
    let text = text.map_err(|e| refused(format!("{MANIFEST}: {e}")))?;
    let manifest: Manifest =
        toml::from_str(text).map_err(|e| refused(format!("{MANIFEST}: {e}")))?;
    let mut package = check(manifest, publisher)?;

    let is_hidden = |path: &&String| path.split('/').any(|part| part.starts_with('.'));
    if let Some(hidden) = files.files().keys().find(is_hidden) {
        return Err(refused(format!("{hidden} is hidden: leave it out")));
    }
    let found = secrets::find(&files);
    if !allow_secrets && !found.is_empty() {
        return Err(refused(format!(
            "a published package cannot be taken back, and this one seems to hold secrets: {}",
            found.join("; ")
        )));
    }
    package.size = bundle.len() as u64;
    package.content_id = blake3::hash(&bundle).to_hex().to_string();
    Ok(PackageDraft { package, bundle })
}

fn check(manifest: Manifest, publisher: &str) -> Result<CatalogPackage, CatalogError> {
    let head = manifest.package;
    if !is_package_name(&head.name) {
        return Err(refused(format!(
            "'{}' cannot be a package's name: use letters, digits, '.', '_' and '-', begin with a \
             letter or digit, at most 64",
            head.name
        )));
    }
    let version = Version::parse(&head.version)
        .map_err(|e| refused(format!("the version must look like 1.0.0: {e}")))?;
    if head.license.trim().is_empty() {
        return Err(refused(
            "the license is empty: say who may use this and how",
        ));
    }
    let description = head.description.unwrap_or_default();
    if description.len() > LONGEST_DESCRIPTION {
        let most = LONGEST_DESCRIPTION;
        return Err(refused(format!(
            "the description is longer than {most} characters"
        )));
    }
    if manifest.dependencies.len() > MOST_DEPENDENCIES {
        return Err(refused(format!(
            "more than {MOST_DEPENDENCIES} dependencies"
        )));
    }
    for (reference, range) in &manifest.dependencies {
        let (name, node) = reference.split_once('@').unwrap_or((reference, publisher));
        if !is_package_name(name) || !is_hash(node) {
            return Err(refused(format!(
                "'{reference}' names no package: write \"name\", or \"name@<node id>\" for one of \
                 another node"
            )));
        }
        VersionReq::parse(range).map_err(|e| {
            refused(format!(
                "'{range}' for {reference} is no version range: {e}"
            ))
        })?;
    }
    Ok(CatalogPackage {
        name: head.name,
        publisher: publisher.to_string(),
        version: version.to_string(),
        content_id: String::new(),
        size: 0,
        license: head.license,
        description,
        tags: head.tags,
        dependencies: manifest.dependencies,
    })
}

#[cfg(test)]
#[path = "tests/manifest.rs"]
mod tests;
