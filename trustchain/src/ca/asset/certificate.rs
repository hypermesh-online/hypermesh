// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What a node sends for a certificate, and what it checks in the answer.

use std::net::IpAddr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, ensure, Context, Result};
use hypermesh_lib::{
    authz::Direction, AssetId, GrantScope, NetworkId, NodeId, NodeSigner, OperationScope,
    ProofVerifyContext, StateRequirements,
};
use rcgen::{CertificateParams, CertificateSigningRequestParams, KeyPair, PublicKey, SanType};
use serde::{Deserialize, Serialize};
use x509_parser::prelude::{FromDer, X509Certificate};

use super::facts::CertificateFacts;
use crate::ct::log::{Receipt, SignedHead};
use crate::identity::FalconIdentity;
use crate::proof_of_state::prove;

const MAX_CSR_BYTES: usize = 8 * 1024;
const MAX_NAMES: usize = 16;
const MAX_ADDRESSES: usize = 4;

/// What a certificate is to be for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub asset: String,
    /// Names registered for the asset.
    pub names: Vec<String>,
    /// Addresses of the node that asks.
    pub addresses: Vec<IpAddr>,
}

/// A request for a certificate.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CertificateOrder {
    pub asset: String,
    /// PKCS #10 in DER, signed with the key that the certificate is for.
    csr: Vec<u8>,
    /// The size of the owner's log when the asker last saw it.
    pub(super) seen: u64,
    /// A state proof made for this request.
    pub(super) proof: Vec<u8>,
}

/// What an order asks for, once its signature was found good.
pub(super) struct Request {
    pub(super) names: Vec<String>,
    pub(super) addresses: Vec<IpAddr>,
    pub(super) key: PublicKey,
}

/// Whom a certificate is made out to.
pub(super) struct Holder<'a> {
    pub(super) node: &'a str,
    pub(super) names: &'a [String],
    pub(super) addresses: &'a [IpAddr],
    pub(super) uri: String,
    pub(super) key: &'a PublicKey,
}

impl CertificateOrder {
    /// The order's signing request, if it is one we would sign.
    pub(super) fn request(&self) -> Result<Request> {
        ensure!(self.csr.len() <= MAX_CSR_BYTES, "the request is too large");
        let csr = CertificateSigningRequestParams::from_der(&self.csr.as_slice().into())
            .map_err(|e| anyhow!("the signing request does not hold: {e}"))?;
        let (mut names, mut addresses) = (Vec::new(), Vec::new());
        for name in csr.params.subject_alt_names {
            match name {
                SanType::DnsName(name) => names.push(checked_name(name.as_str())?),
                SanType::IpAddress(address) => addresses.push(address),
                other => bail!("a certificate is not made out to {other:?}"),
            }
        }
        ensure!(
            names.len() <= MAX_NAMES && addresses.len() <= MAX_ADDRESSES,
            "the request names too much"
        );
        Ok(Request {
            names,
            addresses,
            key: csr.public_key,
        })
    }

    /// What the proof of this order has to be about.
    pub(super) fn context(
        &self,
        issuer: &str,
        asker_key: &[u8],
        network: NetworkId,
        challenge: [u8; 32],
    ) -> Result<ProofVerifyContext> {
        let mut session_id = [0u8; 32];
        hex::decode_to_slice(issuer, &mut session_id).context("the issuer is not a node id")?;
        Ok(ProofVerifyContext {
            session_id,
            challenge,
            epoch: 0,
            peer_pubkey: asker_key.to_vec(),
            network_id: network,
            legacy_scope: None,
            scope: OperationScope::Asset(AssetId(self.asset.clone()), GrantScope::Use),
            work_preimage: self.csr.clone(),
            requirements: StateRequirements::default(),
            now: SystemTime::now(),
            direction: Direction::InitiatorToResponder,
            bilateral: None,
        })
    }
}

/// A DNS name in lower case. No wildcards: a name is registered for an asset, not a zone.
fn checked_name(name: &str) -> Result<String> {
    let label = |label: &str| {
        let known = |c: u8| c.is_ascii_alphanumeric() || c == b'-' || c == b'_';
        (1..=63).contains(&label.len())
            && label.bytes().all(known)
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    ensure!(
        name.len() <= 253 && name.split('.').all(label),
        "`{name}` is not a name a certificate can carry"
    );
    Ok(name.to_ascii_lowercase())
}

/// An order on its way, with the key it is for.
pub struct PendingCertificate {
    key: KeyPair,
    issuer: String,
    order: CertificateOrder,
}

impl PendingCertificate {
    /// Make a key, and the order for a certificate from the node `issuer`. `challenge` is what
    /// that node answered, `seen` the last head of its log that we know.
    pub async fn create(
        us: &(dyn NodeSigner + Send + Sync),
        issuer: &str,
        network: NetworkId,
        wanted: &Wanted,
        challenge: [u8; 32],
        seen: Option<&SignedHead>,
    ) -> Result<Self> {
        let key = KeyPair::generate().context("make a key")?;
        let mut params = CertificateParams::default();
        for name in &wanted.names {
            let name = SanType::DnsName(checked_name(name)?.try_into()?);
            params.subject_alt_names.push(name);
        }
        let addresses = wanted.addresses.iter().copied();
        params
            .subject_alt_names
            .extend(addresses.map(SanType::IpAddress));
        let mut order = CertificateOrder {
            asset: wanted.asset.clone(),
            csr: params.serialize_request(&key)?.der().to_vec(),
            seen: seen.map_or(0, |head| head.size),
            proof: Vec::new(),
        };
        let ctx = order.context(issuer, us.public_key_bytes(), network, challenge)?;
        order.proof = prove(us, &ctx).await?;
        Ok(Self {
            key,
            issuer: issuer.to_string(),
            order,
        })
    }

    pub fn order(&self) -> &CertificateOrder {
        &self.order
    }

    /// Check the answer. Returns what the certificate says, and its private key as PEM.
    pub fn accept(
        self,
        issued: &AssetCertificate,
        seen: Option<&SignedHead>,
    ) -> Result<(CertificateFacts, String)> {
        let facts = issued.check(&self.issuer, seen)?;
        let (_, certificate) = X509Certificate::from_der(&issued.certificate)?;
        ensure!(
            certificate.public_key().subject_public_key.data == self.key.public_key_raw(),
            "the certificate is for another key"
        );
        ensure!(
            facts.asset == self.order.asset,
            "the certificate is for another asset"
        );
        Ok((facts, self.key.serialize_pem()))
    }
}

/// A certificate, with all it takes to check it when nothing is known but the owner's node id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetCertificate {
    /// DER.
    pub certificate: Vec<u8>,
    /// The owner's root, DER.
    pub root: Vec<u8>,
    pub(super) root_signature: Vec<u8>,
    /// The owner's FALCON-1024 public key, whose hash is its node id.
    pub(super) issuer_key: Vec<u8>,
    pub receipt: Receipt,
}

impl AssetCertificate {
    /// Whether the node `issuer` made this certificate, it is valid now, and it is in that node's
    /// log, which has only grown since `seen`. Whether it was revoked only the issuer can say.
    pub fn check(&self, issuer: &str, seen: Option<&SignedHead>) -> Result<CertificateFacts> {
        ensure!(
            NodeId::from_public_key(&self.issuer_key).to_hex() == issuer,
            "the certificate comes from another node than {issuer}"
        );
        let digest = root_digest(&self.root);
        ensure!(
            FalconIdentity::verify_signature(&self.issuer_key, &digest, &self.root_signature)
                .unwrap_or(false),
            "the root is not signed by {issuer}"
        );
        let facts = CertificateFacts::read(&self.certificate)?;
        ensure!(
            facts.issuer == issuer,
            "the certificate names another issuer"
        );
        signed_by_root(&self.certificate, &self.root)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
        ensure!(
            Duration::from_secs(facts.not_before) <= now,
            "the certificate is not valid yet"
        );
        ensure!(
            now < Duration::from_secs(facts.not_after),
            "the certificate has expired"
        );
        self.receipt
            .check(&self.certificate, &self.issuer_key, seen)?;
        Ok(facts)
    }
}

fn signed_by_root(certificate: &[u8], root: &[u8]) -> Result<()> {
    let (_, certificate) = X509Certificate::from_der(certificate)?;
    let (_, root) = X509Certificate::from_der(root)?;
    ensure!(
        root.is_ca() && !certificate.is_ca(),
        "the certificate is not one of an asset"
    );
    ensure!(
        certificate.issuer() == root.subject()
            && certificate
                .verify_signature(Some(root.public_key()))
                .is_ok(),
        "the certificate is not signed by the root"
    );
    Ok(())
}

pub(super) fn root_digest(root: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new_derive_key("hypermesh asset authority root v1");
    *hasher.update(root).finalize().as_bytes()
}

/// How a certificate names its asset and that asset's owner.
pub(super) fn uri(issuer: &str, asset: &str) -> String {
    format!("hypermesh://{issuer}/{asset}")
}
