// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The certificate authority of one node's assets.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, ensure, Result};
use async_trait::async_trait;
use hypermesh_lib::{
    ContextualProofVerifier, NetworkId, NodeId, NodeSigner, OperationScope, ProofVerifyContext,
};
use parking_lot::Mutex;

use super::certificate::{uri, AssetCertificate, CertificateOrder, Holder, Request};
use super::root::Root;
use crate::ct::log::{now, CertificateLog, Issued, LogPage, LoggedCertificate, Revocation};
use crate::proof_of_state::{ProofGate, ScopedAuthority};

const CHALLENGE_LIFE: Duration = Duration::from_secs(60);
/// Valid certificates of one node for one asset. Each stays in the log for good.
const MAX_VALID: usize = 32;

/// What the owner's records say about one of its assets and one node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    /// For how long the node may hold a certificate.
    pub valid_secs: u64,
    /// The names registered for the asset.
    pub names: Vec<String>,
    /// Whether everybody may know of the asset.
    pub public: bool,
}

/// The owner's records.
#[async_trait]
pub trait AssetRecords: Send + Sync {
    /// `None` if the asset is not this node's own, or `node` may not use it.
    async fn standing(&self, asset: &str, node: &str) -> Option<Standing>;
}

/// Who sent an order.
#[derive(Debug, Clone, Copy)]
pub struct Asker<'a> {
    /// The FALCON-1024 key it proved to hold when it connected.
    pub public_key: &'a [u8],
    /// Where it is connected from; `None` for this node itself.
    pub address: Option<IpAddr>,
}

pub struct AssetAuthority {
    identity: Arc<dyn NodeSigner + Send + Sync>,
    network: NetworkId,
    records: Arc<dyn AssetRecords>,
    root: Root,
    gate: ProofGate,
    /// The challenge given to each node, until it is used or old.
    challenges: Mutex<HashMap<String, ([u8; 32], Instant)>>,
    log: Mutex<CertificateLog>,
}

/// The node an order was allowed for. Its proof must be that node's.
struct Allowed<'a>(&'a str);

impl ScopedAuthority for Allowed<'_> {
    fn resolve_legacy_scope(&self, _: &[u8; 32]) -> Option<NetworkId> {
        None
    }

    fn is_revoked(&self, _: &str) -> bool {
        false // A revoked grant leaves no standing.
    }

    fn authorize(&self, _: &ProofVerifyContext, peer: &str) -> Result<()> {
        ensure!(peer == self.0, "{peer} may not use the asset");
        Ok(())
    }
}

impl AssetAuthority {
    /// The authority whose root and log are in `dir`; it begins them if there are none.
    pub fn open(
        dir: &Path,
        identity: Arc<dyn NodeSigner + Send + Sync>,
        network: NetworkId,
        records: Arc<dyn AssetRecords>,
    ) -> Result<Self> {
        let root = Root::open(dir, identity.as_ref())?;
        Ok(Self {
            log: Mutex::new(CertificateLog::open(dir, identity.clone())?),
            gate: ProofGate::new()?,
            challenges: Mutex::default(),
            identity,
            network,
            records,
            root,
        })
    }

    /// The root that every certificate of this node is signed with. Whoever trusts it for TLS
    /// trusts this node with every name.
    pub fn root_pem(&self) -> String {
        pem::encode(&pem::Pem::new("CERTIFICATE", self.root.der.clone()))
    }

    /// A challenge for the next order of `node`. It replaces the one before.
    pub fn challenge(&self, node: &str) -> [u8; 32] {
        let mut challenge = [0u8; 32];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut challenge);
        let mut open = self.challenges.lock();
        open.retain(|_, (_, given)| given.elapsed() < CHALLENGE_LIFE);
        open.insert(node.to_string(), (challenge, Instant::now()));
        challenge
    }

    /// Judge an order, and if it is good, make and log the certificate.
    pub async fn issue(
        &self,
        order: &CertificateOrder,
        asker: Asker<'_>,
    ) -> Result<AssetCertificate> {
        let node = NodeId::from_public_key(asker.public_key).to_hex();
        // Whatever comes of the order, its challenge is used up.
        let challenge = self.challenges.lock().remove(&node);
        let challenge = challenge.filter(|(_, given)| given.elapsed() < CHALLENGE_LIFE);
        let (challenge, _) = challenge.ok_or_else(|| {
            anyhow!("the request answers no challenge: it is late, or was used before")
        })?;
        let request = order.request()?;
        let standing = self.records.standing(&order.asset, &node).await;
        // The same answer for an asset that does not exist: which ones do is not the asker's
        // business.
        let standing = standing.ok_or_else(|| anyhow!("the asset is not shared with this node"))?;
        let ctx = order.context(
            self.identity.node_id(),
            asker.public_key,
            self.network,
            challenge,
        )?;
        self.prove_right(&order.proof, &ctx, &node).await?;
        belongs(&request, &standing, asker.address)?;
        self.sign_and_log(order, &request, &standing, &node)
    }

    async fn prove_right(&self, proof: &[u8], ctx: &ProofVerifyContext, node: &str) -> Result<()> {
        let allowed = Allowed(node);
        let judge = self.gate.judge(&allowed);
        let token = judge.verify(proof, ctx).await?;
        let OperationScope::Asset(asset, act) = &ctx.scope else {
            bail!("a certificate is for an asset");
        };
        judge.authorize_asset(token, &ctx.token_use_context(), asset, *act)?;
        Ok(())
    }

    fn sign_and_log(
        &self,
        order: &CertificateOrder,
        request: &Request,
        standing: &Standing,
        node: &str,
    ) -> Result<AssetCertificate> {
        let holder = Holder {
            node,
            names: &request.names,
            addresses: &request.addresses,
            uri: uri(self.identity.node_id(), &order.asset),
            key: &request.key,
        };
        let certificate = self.root.sign(&holder, &serial(), standing.valid_secs)?;
        let mut log = self.log.lock();
        ensure!(
            valid(&log, &order.asset, node).count() < MAX_VALID,
            "this node holds {MAX_VALID} valid certificates for the asset already"
        );
        // A certificate that is not in the log is given to nobody.
        let entry = LoggedCertificate::new(&certificate, standing.public);
        let receipt = log.append(entry, order.seen)?;
        Ok(AssetCertificate {
            certificate,
            root: self.root.der.clone(),
            root_signature: self.root.signature.clone(),
            issuer_key: self.identity.public_key_bytes().to_vec(),
            receipt,
        })
    }

    /// A certificate this node issued, and whether it was revoked. `seen` is the size of the log
    /// when the asker last saw it.
    pub fn find(
        &self,
        serial: &str,
        seen: u64,
    ) -> Result<Option<(AssetCertificate, Option<Revocation>)>> {
        let log = self.log.lock();
        let Some((entry, receipt)) = log.receipt(serial, seen)? else {
            return Ok(None);
        };
        let found = AssetCertificate {
            certificate: entry.der()?,
            root: self.root.der.clone(),
            root_signature: self.root.signature.clone(),
            issuer_key: self.identity.public_key_bytes().to_vec(),
            receipt,
        };
        let revoked = log.get(serial).and_then(|issued| issued.revoked.clone());
        Ok(Some((found, revoked)))
    }

    pub fn revoke(&self, serial: &str, reason: &str) -> Result<()> {
        self.log.lock().revoke(serial, reason)
    }

    /// Revoke what `node` holds for `asset`. Returns how many certificates that were.
    pub fn revoke_all(&self, asset: &str, node: &str, reason: &str) -> Result<usize> {
        let mut log = self.log.lock();
        let theirs = valid(&log, asset, node).map(|issued| issued.facts.serial.clone());
        let serials: Vec<_> = theirs.collect();
        for serial in &serials {
            log.revoke(serial, reason)?;
        }
        Ok(serials.len())
    }

    /// Every certificate this node issued, oldest first.
    pub fn issued(&self) -> Vec<Issued> {
        let mut all: Vec<_> = self.log.lock().issued().cloned().collect();
        all.sort_by_key(|issued| issued.logged_at);
        all
    }

    /// The log from entry `from` on, as others may see it.
    pub fn log_page(&self, from: u64) -> LogPage {
        self.log.lock().page(from)
    }
}

/// The certificates of `node` for `asset` that are neither expired nor revoked.
fn valid<'a>(
    log: &'a CertificateLog,
    asset: &'a str,
    node: &'a str,
) -> impl Iterator<Item = &'a Issued> {
    let now = now().as_secs();
    log.issued().filter(move |issued| {
        let facts = &issued.facts;
        let valid = facts.not_after > now && issued.revoked.is_none();
        valid && facts.asset == asset && facts.node == node
    })
}

/// The names must be the asset's, and the addresses the asker's.
fn belongs(request: &Request, standing: &Standing, address: Option<IpAddr>) -> Result<()> {
    let known = |name: &String| standing.names.iter().any(|n| n.eq_ignore_ascii_case(name));
    if let Some(name) = request.names.iter().find(|name| !known(name)) {
        bail!("`{name}` is not registered for the asset");
    }
    let Some(from) = address else {
        return Ok(());
    };
    if let Some(other) = request.addresses.iter().find(|a| **a != from) {
        bail!("the request comes from {from}, not from {other}");
    }
    Ok(())
}

/// 16 random bytes that read as a positive number without a leading zero.
fn serial() -> [u8; 16] {
    let mut serial = [0u8; 16];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut serial);
    serial[0] = serial[0] & 0x7f | 0x40;
    serial
}
