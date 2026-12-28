// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Names: each node keeps its own, and those of its assets it tells whoever may
//! know of the asset.

use std::net::Ipv6Addr;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::client::{parse, HyperMeshClient};
use crate::error::SdkError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Name {
    pub name: String,
    pub address: String,
}

/// What a name stands for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub name: String,
    pub address: String,
    pub asset: Option<String>,
    /// Node ID of who says so.
    pub owner: String,
}

/// See [`HyperMeshClient::dns`].
#[derive(Debug, Clone, Copy)]
pub struct DnsApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl DnsApi<'_> {
    /// What a name stands for, on this node or a connected one; `None` if none
    /// of them has it. `owner` is the only node whose word counts; without it,
    /// two peers with the name are an error.
    pub async fn find(self, name: &str, owner: Option<&str>) -> Result<Option<Found>, SdkError> {
        let params = json!({ "name": name, "owner": owner });
        let found = self.client.raw_call("dns.resolve", params).await?;
        if found["address"].is_null() {
            return Ok(None);
        }
        parse(found).map(Some)
    }

    /// The address of a name; `None` if neither this node nor a connected one
    /// has it.
    pub async fn resolve(self, name: &str) -> Result<Option<String>, SdkError> {
        #[derive(Deserialize)]
        struct Resolved {
            address: Option<String>,
        }
        let params = json!({ "name": name });
        let resolved: Resolved = self.client.call("dns.resolve", params).await?;
        Ok(resolved.address)
    }

    /// Record a name for an asset of this node. Whoever may know of the asset
    /// can find it, and certificates for the asset may carry it.
    pub async fn register_for(
        self,
        asset_id: &str,
        name: &str,
        address: Ipv6Addr,
    ) -> Result<Name, SdkError> {
        let params = json!({ "name": name, "addr": address, "asset": asset_id });
        self.client.call("dns.register", params).await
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
