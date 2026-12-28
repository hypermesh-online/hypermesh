// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The root key of a node's authority. It is made once and kept.

use std::path::Path;

use anyhow::{ensure, Context, Result};
use hypermesh_lib::{private_dir, replace_file, NodeSigner};
use rcgen::{
    BasicConstraints, Certificate, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose, SanType, SerialNumber,
};
use time::{Duration, OffsetDateTime};

use super::certificate::{root_digest, Holder};

const VALID: Duration = Duration::days(3650);
/// Certificates count from a little earlier, for readers whose clock is behind.
const BACKDATED: Duration = Duration::minutes(5);

pub(super) struct Root {
    key: KeyPair,
    /// What the signing library wants to see of the issuer. Its bytes are not `der`.
    issuer: Certificate,
    pub(super) der: Vec<u8>,
    /// The node's FALCON-1024 signature over `der`.
    pub(super) signature: Vec<u8>,
}

impl Root {
    /// Read the root in `dir`, or make one.
    pub(super) fn open(dir: &Path, node: &(dyn NodeSigner + Send + Sync)) -> Result<Self> {
        private_dir(dir).with_context(|| format!("create {}", dir.display()))?;
        let (key_file, root_file) = (dir.join("root.key"), dir.join("root.der"));
        if !root_file.exists() {
            let key = KeyPair::generate().context("make a root key")?;
            let root = params(node.node_id())?.self_signed(&key)?;
            replace_file(&key_file, key.serialize_pem().as_bytes())?;
            // Last, because it says that both are there.
            replace_file(&root_file, root.der())?;
        }
        let context = || format!("the authority's root in {}", dir.display());
        let key = std::fs::read_to_string(&key_file).with_context(context)?;
        let key = KeyPair::from_pem(&key).with_context(context)?;
        let der = std::fs::read(&root_file).with_context(context)?;
        let (_, parsed) = x509_parser::parse_x509_certificate(&der).with_context(context)?;
        ensure!(
            parsed.public_key().subject_public_key.data == key.public_key_raw(),
            "{}: the key is another one's",
            context()
        );
        Ok(Self {
            issuer: params(node.node_id())?.self_signed(&key)?,
            signature: node.sign(&root_digest(&der))?,
            key,
            der,
        })
    }

    /// A certificate for the key of `holder`.
    pub(super) fn sign(&self, holder: &Holder, serial: &[u8], valid_secs: u64) -> Result<Vec<u8>> {
        let mut params = CertificateParams::default();
        let name = &mut params.distinguished_name;
        name.push(DnType::CommonName, holder.node);
        let addresses = holder.addresses.iter().copied().map(SanType::IpAddress);
        params.subject_alt_names = addresses.collect();
        for name in holder.names {
            let name = SanType::DnsName(name.as_str().try_into()?);
            params.subject_alt_names.push(name);
        }
        let uri = holder.uri.as_str().try_into()?;
        params.subject_alt_names.push(SanType::URI(uri));
        params.serial_number = Some(SerialNumber::from_slice(serial));
        params.is_ca = IsCa::ExplicitNoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![
            ExtendedKeyUsagePurpose::ServerAuth,
            ExtendedKeyUsagePurpose::ClientAuth,
        ];
        params.use_authority_key_identifier_extension = true;
        let now = OffsetDateTime::now_utc();
        params.not_before = now - BACKDATED;
        params.not_after = now + Duration::seconds(i64::try_from(valid_secs)?);
        let certificate = params.signed_by(holder.key, &self.issuer, &self.key)?;
        Ok(certificate.der().to_vec())
    }
}

fn params(node: &str) -> Result<CertificateParams> {
    let mut params = CertificateParams::default();
    let name = &mut params.distinguished_name;
    name.push(DnType::OrganizationName, "HyperMesh asset authority");
    name.push(DnType::CommonName, node);
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    let now = OffsetDateTime::now_utc();
    (params.not_before, params.not_after) = (now - BACKDATED, now + VALID);
    Ok(params)
}
