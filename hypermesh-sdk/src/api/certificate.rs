// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! TLS certificates for assets. Every node is the authority of its own assets;
//! whoever an asset is shared with gets one from its owner.

use std::net::IpAddr;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::client::HyperMeshClient;
use crate::error::SdkError;

/// What a certificate says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Certificate {
    pub serial: String,
    pub asset: String,
    /// Node ID of the asset's owner.
    pub issuer: String,
    /// Node ID of who holds its key.
    pub node: String,
    pub names: Vec<String>,
    pub addresses: Vec<IpAddr>,
    /// Unix time.
    pub not_before: u64,
    pub not_after: u64,
}

/// A certificate this node holds, in files that a TLS server can read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    #[serde(flatten)]
    pub certificate: Certificate,
    pub certificate_file: PathBuf,
    pub key_file: PathBuf,
    /// What a client has to trust.
    pub root_file: PathBuf,
}

/// What the issuer says of a certificate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub valid: bool,
    /// Why it is not valid.
    pub reason: Option<String>,
    pub certificate: Certificate,
}

/// See [`HyperMeshClient::certificate`].
#[derive(Debug, Clone, Copy)]
pub struct CertificateApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl CertificateApi<'_> {
    /// Get a certificate for an asset. `owner` is its owner's node ID; `None`
    /// if this node knows whose it is. The names must be registered for the
    /// asset, the addresses this node's.
    pub async fn issue(
        self,
        asset_id: &str,
        owner: Option<&str>,
        names: &[&str],
        addresses: &[IpAddr],
    ) -> Result<Held, SdkError> {
        let params = json!({
            "asset_id": asset_id,
            "owner": owner,
            "names": names,
            "addresses": addresses,
        });
        self.client.call("trustchain.issue", params).await
    }

    /// Ask the issuer whether a certificate (PEM) stands. It is not valid if
    /// the issuer cannot be asked.
    pub async fn validate(self, pem: &str) -> Result<Verdict, SdkError> {
        let params = json!({ "certificate": pem });
        self.client.call("trustchain.validate", params).await
    }

    /// Revoke a certificate this node issued.
    pub async fn revoke(self, serial: &str, reason: &str) -> Result<(), SdkError> {
        let params = json!({ "serial": serial, "reason": reason });
        self.client.raw_call("trustchain.revoke", params).await?;
        Ok(())
    }

    /// The certificates this node holds, expired ones too.
    pub async fn held(self) -> Result<Vec<Held>, SdkError> {
        self.client
            .call_list("trustchain.certs", json!({}), "held")
            .await
    }
}
