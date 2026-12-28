// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Packages: folders of files that a node publishes under a name, in versions.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::client::HyperMeshClient;
use crate::error::SdkError;

/// One version of a package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub name: String,
    /// The node that published it.
    pub publisher: String,
    pub version: String,
    /// The public asset that holds its files.
    pub content_id: String,
    pub size: u64,
    pub license: String,
    pub description: String,
    pub tags: Vec<String>,
    /// What it needs: `name`, of the same publisher, or `name@<node id>`, and which versions.
    pub dependencies: BTreeMap<String, String>,
}

/// A package just published.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Published {
    #[serde(flatten)]
    pub package: Package,
    /// Hidden files of the folder, which are not published.
    pub left_out: Vec<String>,
}

/// A package in the folder it was installed in.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Installed {
    pub name: String,
    pub publisher: String,
    pub version: String,
    /// The versions asked for. None: it is there because another package needs it.
    pub wanted: Option<String>,
    pub folder: PathBuf,
    /// `kept`, `installed` or `replaced`.
    pub action: String,
}

/// See [`HyperMeshClient::package`].
#[derive(Debug, Clone, Copy)]
pub struct PackageApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl PackageApi<'_> {
    /// Publish the folder at this absolute path, which has a `package.toml`, as this node.
    pub async fn publish(self, folder: &Path) -> Result<Published, SdkError> {
        let params = json!({ "folder": folder });
        self.client.call("package.publish", params).await
    }

    /// Install `package`, and what it needs, into the folder at this absolute path. `versions` is a
    /// range like `^1.2`; without it the newest version is taken, and later ones compatible with it.
    pub async fn install(
        self,
        package: &str,
        versions: Option<&str>,
        into: &Path,
    ) -> Result<Vec<Installed>, SdkError> {
        let params = json!({ "package": package, "version": versions, "into": into });
        let client = self.client;
        client
            .call_list("package.install", params, "packages")
            .await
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
