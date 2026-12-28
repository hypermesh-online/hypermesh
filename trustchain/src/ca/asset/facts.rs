// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What the certificate of an asset says.

use std::net::IpAddr;

use anyhow::{ensure, Context, Result};
use serde::Serialize;
use x509_parser::extensions::GeneralName;
use x509_parser::prelude::{FromDer, X509Certificate};

/// What a certificate says of itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CertificateFacts {
    pub serial: String,
    pub asset: String,
    /// The asset's owner.
    pub issuer: String,
    /// The node that holds the key.
    pub node: String,
    pub names: Vec<String>,
    pub addresses: Vec<IpAddr>,
    /// Seconds since 1970.
    pub not_before: u64,
    pub not_after: u64,
}

impl CertificateFacts {
    /// Read a certificate in DER. Nothing of it is checked.
    pub fn read(certificate: &[u8]) -> Result<CertificateFacts> {
        let (rest, certificate) = X509Certificate::from_der(certificate)?;
        ensure!(rest.is_empty(), "something follows the certificate");
        let (mut names, mut addresses, mut owned) = (Vec::new(), Vec::new(), None);
        let alternative = certificate.subject_alternative_name()?;
        for name in alternative
            .iter()
            .flat_map(|names| &names.value.general_names)
        {
            match name {
                GeneralName::DNSName(name) => names.push(name.to_string()),
                GeneralName::IPAddress(bytes) => addresses.push(address(bytes)?),
                GeneralName::URI(uri) => owned = uri.strip_prefix("hypermesh://"),
                _ => {}
            }
        }
        let (issuer, asset) = owned
            .and_then(|owned| owned.split_once('/'))
            .context("the certificate names no asset")?;
        let node = certificate.subject().iter_common_name().next();
        let seconds = |time: x509_parser::time::ASN1Time| u64::try_from(time.timestamp());
        Ok(CertificateFacts {
            serial: hex::encode(certificate.raw_serial()),
            asset: asset.to_string(),
            issuer: issuer.to_string(),
            node: node
                .and_then(|name| name.as_str().ok())
                .context("the certificate names no node")?
                .to_string(),
            names,
            addresses,
            not_before: seconds(certificate.validity().not_before)?,
            not_after: seconds(certificate.validity().not_after)?,
        })
    }
}

fn address(bytes: &[u8]) -> Result<IpAddr> {
    if let Ok(v6) = <[u8; 16]>::try_from(bytes) {
        return Ok(v6.into());
    }
    let v4 = <[u8; 4]>::try_from(bytes).context("the certificate names an odd address")?;
    Ok(v4.into())
}
