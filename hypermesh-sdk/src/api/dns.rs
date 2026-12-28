// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Names: each node resolves its own.

use std::net::Ipv6Addr;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::client::HyperMeshClient;
use crate::error::SdkError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Name {
    pub name: String,
    pub address: String,
}

/// See [`HyperMeshClient::dns`].
#[derive(Debug, Clone, Copy)]
pub struct DnsApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl DnsApi<'_> {
    /// `None` if this node does not know the name.
    pub async fn resolve(self, name: &str) -> Result<Option<String>, SdkError> {
        #[derive(Deserialize)]
        struct Resolved {
            address: Option<String>,
        }
        let params = json!({ "name": name });
        let resolved: Resolved = self.client.call("dns.resolve", params).await?;
        Ok(resolved.address)
    }

    /// Record a name on this node's chain. Peers do not learn of it.
    pub async fn register(self, name: &str, address: Ipv6Addr) -> Result<Name, SdkError> {
        let params = json!({ "name": name, "addr": address });
        self.client.call("dns.register", params).await
    }

    pub async fn list(self) -> Result<Vec<Name>, SdkError> {
        self.client
            .call_list("dns.list", json!({}), "records")
            .await
    }
}
