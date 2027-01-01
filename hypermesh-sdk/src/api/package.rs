// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Packages: folders of files that a node publishes under a name, in versions.

use std::path::{Path, PathBuf};

use hypermesh_lib::bundle::Bundle;
pub use hypermesh_lib::package::Package;
use hypermesh_lib::package::PackageWish;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::asset::Stored;
use crate::client::{parse, HyperMeshClient};
use crate::error::SdkError;
use crate::installed::Installation as Folder;
pub use crate::installed::{Action, Installed, Locked};

/// A package just published.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Published {
    #[serde(flatten)]
    pub package: Package,
    /// Hidden files of the folder, which are not published.
    pub left_out: Vec<String>,
    /// How many linked nodes know of it by now. Until one does, nobody else can install it.
    pub known_by: usize,
    /// What became of its files.
    pub stored: Stored,
}

/// What to install. The default is all that the folder's `package.lock` names.
#[derive(Debug, Clone, Copy, Default)]
pub struct Wanted<'a> {
    /// `name@<node id>`, or the name alone for a package of this node.
    pub package: Option<&'a str>,
    /// Which versions of it will do, like `^1.2`. Without it the range asked for before; the first
    /// time the newest version, and later ones compatible with it.
    pub versions: Option<&'a str>,
    /// Take the newest versions that fit, not those installed.
    pub update: bool,
}

/// What a folder has after an installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Installation {
    pub into: PathBuf,
    pub packages: Vec<Installed>,
    /// What nothing needs any more, and is gone.
    pub removed: Vec<Locked>,
}

/// See [`HyperMeshClient::package`].
#[derive(Debug, Clone, Copy)]
pub struct PackageApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl PackageApi<'_> {
    /// Publish `folder`, which has a `package.toml`, as this node. A file that seems to hold a key or
    /// password is refused; see [`Self::publish_with_secrets`].
    pub async fn publish(self, folder: &Path) -> Result<Published, SdkError> {
        self.publish_as_told(folder, false).await
    }

    /// The same, after somebody has looked at what seems to be a key or password.
    pub async fn publish_with_secrets(self, folder: &Path) -> Result<Published, SdkError> {
        self.publish_as_told(folder, true).await
    }

    async fn publish_as_told(
        self,
        folder: &Path,
        allow_secrets: bool,
    ) -> Result<Published, SdkError> {
        let hidden = |name: &str| name.starts_with('.');
        let (files, left_out) = Bundle::read_folder(folder, hidden).map_err(here)?;
        let files = files.to_bytes();
        let params = json!({ "allow_secrets": allow_secrets });
        let size = files.len() as u64;
        let client = self.client;
        let sent = client.raw_send("package.publish", params, files.as_slice(), size);
        let mut published = sent.await?;
        published["left_out"] = left_out.into();
        parse(published)
    }

    /// Install packages, and what they need, into a folder. Nothing in it is changed before
    /// everything is here, and nothing that somebody changed by hand is replaced.
    pub async fn install(self, wanted: Wanted<'_>, into: &Path) -> Result<Installation, SdkError> {
        let into = std::path::absolute(into).map_err(|e| SdkError::File(e.to_string()))?;
        let folder = Folder::open(&into).map_err(here)?;
        let new = match wanted.package {
            Some(package) => {
                let reference = self.whole(package).await?;
                let earlier = || folder.wanted(&reference);
                let range = wanted.versions.map(str::to_string).or_else(earlier);
                let range = range.unwrap_or_else(|| "*".into());
                Some(PackageWish { reference, range })
            }
            None => None,
        };
        let wishes = folder.wishes(new.as_ref());
        if wishes.is_empty() {
            let nothing = "no package is named, and the folder has none";
            return Err(SdkError::File(nothing.into()));
        }
        let kept = match wanted.update {
            true => Vec::new(),
            false => folder.contents(),
        };
        let params = json!({ "wishes": wishes, "kept": kept });
        let client = self.client;
        let chosen: Vec<Package> = client
            .call_list("package.resolve", params, "packages")
            .await?;
        let plan = folder.plan(&chosen, &wishes).map_err(here)?;
        for package in plan.missing() {
            let files = client.asset().fetch(&package.content).await?;
            plan.unpack(&package, &files).map_err(here)?;
        }
        let removed = plan.removed().to_vec();
        let packages = plan.finish().map_err(here)?;
        Ok(Installation {
            into,
            packages,
            removed,
        })
    }

    /// A name alone is a package of this node.
    async fn whole(self, package: &str) -> Result<String, SdkError> {
        if package.contains('@') {
            return Ok(package.to_string());
        }
        let status = self.client.node().status().await?;
        Ok(format!("{package}@{}", status.node_id))
    }

    /// Every version of a package, the newest first.
    pub async fn versions(self, package: &str) -> Result<Vec<Package>, SdkError> {
        let params = json!({ "package": package });
        let client = self.client;
        client.call_list("package.info", params, "versions").await
    }

    /// The newest version of every package the node knows.
    pub async fn list(self) -> Result<Vec<Package>, SdkError> {
        let client = self.client;
        client
            .call_list("package.list", json!({}), "packages")
            .await
    }
}

/// What went wrong with the files on this machine.
fn here(error: anyhow::Error) -> SdkError {
    SdkError::File(format!("{error:#}"))
}
