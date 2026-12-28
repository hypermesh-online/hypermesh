// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Dashboards: web pages kept as assets. Nothing serves them to browsers yet.

use std::collections::BTreeMap;

use base64::Engine;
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

    pub async fn list(self) -> Result<Vec<Dashboard>, SdkError> {
        self.client
            .call_list("dashboard.list", json!({}), "dashboards")
            .await
    }
}
