// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Dashboards: web pages kept as assets. Nothing serves them to browsers yet.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Context;
use base64::Engine;
use hypermesh_lib::bundle::Bundle;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::client::HyperMeshClient;
use crate::error::SdkError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dashboard {
    /// Hash (hex) of the dashboard's files and manifest.
    pub hash: String,
    /// The block of this node's chain that records it.
    pub block: u64,
    /// These are missing if the files are no longer on this node.
    pub name: Option<String>,
    pub version: Option<String>,
    pub domain: Option<String>,
}

/// See [`HyperMeshClient::dashboard`].
#[derive(Debug, Clone, Copy)]
pub struct DashboardApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl DashboardApi<'_> {
    /// Deploy the given files, by path, under a `dashboard.toml` manifest.
    pub async fn deploy(
        self,
        name: &str,
        manifest_toml: &str,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Dashboard, SdkError> {
        let base64 = base64::engine::general_purpose::STANDARD;
        let encode = |(path, data): (&String, &Vec<u8>)| (path.clone(), base64.encode(data));
        let files: BTreeMap<_, _> = files.iter().map(encode).collect();
        let params = json!({ "name": name, "manifest_toml": manifest_toml, "files": files });
        self.client.call("dashboard.deploy", params).await
    }

    /// Deploy the folder of a `dashboard.toml`, with the folders it names under `[access]`.
    pub async fn deploy_folder(self, folder: &Path) -> Result<Dashboard, SdkError> {
        let read = read_folder(folder).map_err(|e| SdkError::File(format!("{e:#}")));
        let (name, manifest, files) = read?;
        self.deploy(&name, &manifest, &files).await
    }

    pub async fn list(self) -> Result<Vec<Dashboard>, SdkError> {
        self.client
            .call_list("dashboard.list", json!({}), "dashboards")
            .await
    }
}

/// What a manifest has to say for its folder to be read. The node checks the rest.
#[derive(Deserialize)]
struct Manifest {
    dashboard: Head,
    access: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Head {
    name: String,
}

type Files = BTreeMap<String, Vec<u8>>;

fn read_folder(folder: &Path) -> anyhow::Result<(String, String, Files)> {
    let path = folder.join("dashboard.toml");
    let text = std::fs::read_to_string(&path).with_context(|| path.display().to_string())?;
    let manifest: Manifest = toml::from_str(&text).with_context(|| path.display().to_string())?;
    let mut files = Files::new();
    for (scope, inside) in &manifest.access {
        let (found, _) = Bundle::read_folder(&folder.join(inside), |_| false)?;
        let named = |(path, file): (&String, &hypermesh_lib::bundle::BundledFile)| {
            (format!("{scope}/{path}"), file.content.clone())
        };
        files.extend(found.files().iter().map(named));
    }
    Ok((manifest.dashboard.name, text, files))
}
