// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Domains recorded on this node. Joining another node's is not there yet.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::client::HyperMeshClient;
use crate::error::SdkError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Domain {
    pub domain: String,
    pub network_id: String,
    pub owner: String,
}

/// See [`HyperMeshClient::domain`].
#[derive(Debug, Clone, Copy)]
pub struct DomainApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl DomainApi<'_> {
    pub async fn register(self, name: &str) -> Result<Domain, SdkError> {
        let params = json!({ "name": name });
        self.client.call("domain.register", params).await
    }

    pub async fn list(self) -> Result<Vec<Domain>, SdkError> {
        self.client
            .call_list("domain.list", json!({}), "domains")
            .await
    }
}
