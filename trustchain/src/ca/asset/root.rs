// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The root key of a node's authority. It is made once and kept.

use std::path::Path;

use anyhow::{anyhow, ensure, Context, Result};
use hypermesh_lib::{private_dir, replace_file, NodeSigner, WireSignedProof};
use rcgen::{
    BasicConstraints, Certificate, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose, SanType, SerialNumber,
};
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
use time::{Duration, OffsetDateTime};

use super::certificate::Holder;
use super::own_proof::{check_own, prove_own};

/// What a root is proved for.
pub(super) const ROOT: &str = "hypermesh asset authority root v2";

const VALID: Duration = Duration::days(3650);
/// Certificates count from a little earlier, for readers whose clock is behind.
const BACKDATED: Duration = Duration::minutes(5);

pub(super) struct Root {
    key: KeyPair,
    /// What the signing library wants to see of the issuer. Its bytes are not `der`.
    issuer: Certificate,
    pub(super) der: Vec<u8>,
    /// The node's own state proof about `der`, from when the root was made.
    pub(super) proof: WireSignedProof,
}

/// Make the root of the node `us` in `dir`, if it has none.
pub async fn begin(dir: &Path, us: &(dyn NodeSigner + Send + Sync)) -> Result<()> {
    Root::open(dir, us).await.map(drop)
}

impl Root {
    /// Read the root in `dir`, or make one.
    pub(super) async fn open(dir: &Path, node: &(dyn NodeSigner + Send + Sync)) -> Result<Self> {
        private_dir(dir).with_context(|| format!("create {}", dir.display()))?;
        let (key_file, root_file) = (dir.join("root.key"), dir.join("root.der"));
        if !root_file.exists() {
            let key = KeyPair::generate().context("make a root key")?;
            let root = params(node.node_id())?.self_signed(&key)?;
            replace_file(&key_file, key.serialize_pem().as_bytes())?;
            // Last, because it says that both are there.
            replace_file(&root_file, root.der())?;
        }
        let proof_file = dir.join("root.proof");
        if !proof_file.exists() {
            let proof = prove_own(node, ROOT, &std::fs::read(&root_file)?).await?;
            replace_file(&proof_file, &bincode::serialize(&proof)?)?;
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
        let proof = std::fs::read(&proof_file).with_context(context)?;
        let proof = bincode::deserialize(&proof).with_context(context)?;
        check_own(&proof, node.node_id(), ROOT, &der).with_context(context)?;
        Ok(Self {
            issuer: params(node.node_id())?.self_signed(&key)?,
            proof,
            key,
            der,
        })
    }

    /// An ECDSA signature over a file, as `openssl dgst -sha256 -verify` reads it. The file must be
    /// text, or it could be a certificate.
    pub(super) fn sign_text(&self, file: &[u8]) -> Result<Vec<u8>> {
        let random = SystemRandom::new();
        let key = self.key.serialized_der();
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, key, &random)
            .map_err(|e| anyhow!("the root key: {e}"))?;
        let signature = key.sign(&random, file).map_err(|_| anyhow!("sign"))?;
        Ok(signature.as_ref().to_vec())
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
