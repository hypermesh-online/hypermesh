// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The user's configuration file (`~/.hypermesh/config.toml`).

use serde_json::{json, Value};

use crate::client::HyperMeshClient;
use crate::error::SdkError;

/// See [`HyperMeshClient::config`].
#[derive(Debug, Clone, Copy)]
pub struct ConfigApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl ConfigApi<'_> {
    pub async fn show(self) -> Result<Value, SdkError> {
        self.client.raw_call("config.show", json!({})).await
    }

    /// The value at a path such as `network.stoq_port`.
    pub async fn get(self, key: &str) -> Result<Value, SdkError> {
        self.client
            .raw_call("config.get", json!({ "key": key }))
            .await
    }

    /// Change a value in the file. A running node reads most of it at start.
    pub async fn set(self, key: &str, value: Value) -> Result<(), SdkError> {
        let params = json!({ "key": key, "value": value });
        self.client.raw_call("config.set", params).await.map(drop)
    }
}
