// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Packages: a folder of files that a node publishes under a name, in versions, and others install.
//!
//! The files are one public asset, a [`Bundle`](blockmatrix::assets::bundle::Bundle). The name is an
//! asset of its own, whose chain has an entry per version that says which asset has the files, what
//! the package needs, and what it is. The entry is signed by the node that wrote it, so the chain is
//! the signed package list: there is no other index.
//!
//! - [`manifest`]: `package.toml`, and what is in the folder beside it
//! - [`secrets`]: what must not be published by mistake
//! - [`record`]: versions on the chain, this node's and its peers'
//! - [`resolve`]: which versions go together

mod manifest;
mod record;
mod resolve;
mod secrets;

use std::path::Path;

use blockmatrix::catalog::{CatalogPackage, PackageDraft, PackageWish};
use blockmatrix::StateProof;
use semver::Version;

use record::PackageId;
pub(crate) use record::{read, Packages};
use resolve::{check_needs, resolve, Publishers};

use crate::registry::{CatalogError, CatalogRegistry};

/// The file that makes a folder a package.
const MANIFEST: &str = "package.toml";
/// Peers refuse a longer chain.
const MOST_VERSIONS: usize = blockmatrix::blockchain::MAX_RECEIVED_CHAIN_ENTRIES;

fn refused<T>(why: impl Into<String>) -> Result<T, CatalogError> {
    Err(CatalogError::Refused(why.into()))
}

impl CatalogRegistry {
    /// Read the package in `folder` and see whether `publisher` could publish it now.
    pub async fn draft_package(
        &self,
        folder: &Path,
        publisher: &str,
        allow_secrets: bool,
    ) -> Result<PackageDraft, CatalogError> {
        let (folder, publisher) = (folder.to_path_buf(), publisher.to_string());
        let reading =
            tokio::task::spawn_blocking(move || manifest::read(&folder, &publisher, allow_secrets));
        let draft = reading.await.map_err(anyhow::Error::from)??;
        self.check_new_version(&draft.package).await?;
        Ok(draft)
    }

    /// Record a version of a package whose files are stored.
    pub async fn publish_package(
        &self,
        package: &CatalogPackage,
        proof: &StateProof,
    ) -> Result<[u8; 32], CatalogError> {
        if proof.stake_proof.stake_holder_id != package.publisher {
            return refused("the state proof is not the publisher's");
        }
        let Some(chain) = &self.chain else {
            return refused("publishing a package needs a chain");
        };
        let _one_at_a_time = self.registering.lock().await;
        self.refresh().await?;
        self.check_new_version(package).await?;
        let id = PackageId::of(package);
        let is_first = self.packages.read().await.versions(&id).is_none();
        let entry = record::entry_for(package, is_first, proof)?;
        let asset = entry.asset_hash;
        let added = chain.add_block(vec![entry]).await;
        added.map_err(|e| anyhow::anyhow!("the chain refused the package: {e}"))?;
        self.refresh().await?;
        Ok(asset)
    }

    /// A version that is published has to be higher than the last, and what it needs has to exist.
    async fn check_new_version(&self, package: &CatalogPackage) -> Result<(), CatalogError> {
        let version = Version::parse(&package.version).map_err(anyhow::Error::from)?;
        let packages = self.packages.read().await;
        if let Some(versions) = packages.versions(&PackageId::of(package)) {
            let newest = versions
                .keys()
                .next_back()
                .filter(|newest| **newest >= version);
            if let Some(newest) = newest {
                let name = &package.name;
                return refused(format!(
                    "'{name}' is at {newest} already; a new version needs a higher number"
                ));
            }
            if versions.len() >= MOST_VERSIONS {
                return refused(format!(
                    "'{}' has {MOST_VERSIONS} versions, and peers take no more",
                    package.name
                ));
            }
        }
        check_needs(&packages, package).map_err(CatalogError::Refused)
    }

    /// Every version of every package this node knows, the newest of each first.
    pub async fn known_packages(&self) -> Vec<CatalogPackage> {
        self.packages.read().await.all().cloned().collect()
    }

    /// The packages that satisfy all `wishes` and each other. See [`resolve`].
    pub async fn resolve_packages(
        &self,
        wishes: &[PackageWish],
        kept: &[String],
    ) -> Result<Vec<CatalogPackage>, CatalogError> {
        let publishers = Publishers {
            allowed: self.trust_policy.allowed_publishers.clone(),
            blocked: self.trust_policy.blocked_publishers.clone(),
        };
        let packages = self.packages.read().await;
        resolve(&packages, &publishers, wishes, kept).map_err(CatalogError::Refused)
    }
}
