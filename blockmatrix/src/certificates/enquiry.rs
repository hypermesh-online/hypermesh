// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What this node asks the owner of an asset, and how it checks the answers.

use std::time::Duration;

use anyhow::{bail, ensure, Context, Result};
use hypermesh_lib::NodeSigner;
use tokio::time::timeout;
use trustchain::ca::asset::{AssetCertificate, CertificateFacts, PendingCertificate, Wanted};
use trustchain::ct::log::{check_log, LogLine, Revocation, SignedHead};

use super::{held, Answer, CertificateDesk, HeldCertificate, Named, Question};
use crate::network::NetworkManager;
use hypermesh_lib::Why;

/// More entries than any log we would read whole.
const MAX_LOG: usize = 100_000;
/// How long a peer may think about a name. The others have answered by then.
const NAME_TIMEOUT: Duration = Duration::from_secs(3);

/// Questions to the node `owner`, which may be this one.
pub struct Enquiry<'a> {
    pub desk: &'a CertificateDesk,
    pub network: Option<&'a NetworkManager>,
    pub owner: &'a str,
}

/// A certificate as its owner speaks for it.
pub struct Verdict {
    pub facts: CertificateFacts,
    pub revoked: Option<Revocation>,
}

/// An owner's log, whole and checked.
pub struct CheckedLog {
    pub head: Option<SignedHead>,
    pub lines: Vec<LogLine>,
}

impl Enquiry<'_> {
    async fn ask(&self, question: &Question) -> Result<Answer> {
        let us = &self.desk.identity;
        let answer = if self.owner == us.node_id {
            let key = us.public_key_bytes();
            self.desk.answer(question, self.owner, key, None).await
        } else {
            let network = self
                .network
                .context("this node is running without a network")?;
            network.ask_for_certificate(self.owner, question).await?
        };
        match answer {
            Answer::Refused(why) => {
                Err(Why::Refused.says(format!("{} refused: {why}", self.owner)))
            }
            answer => Ok(answer),
        }
    }

    /// Get a certificate for an asset of the owner, and keep it with its key.
    pub async fn obtain(&self, wanted: &Wanted) -> Result<HeldCertificate> {
        let Answer::Challenge(challenge) = self.ask(&Question::Challenge).await? else {
            bail!("{} answered another question", self.owner);
        };
        let seen = self.desk.held.head(self.owner)?;
        let (us, network) = (self.desk.identity.as_ref(), self.desk.network);
        let pending =
            PendingCertificate::create(us, self.owner, network, wanted, challenge, seen.as_ref())
                .await?;
        let order = Question::Order(pending.order().clone());
        let Answer::Issued(issued) = self.ask(&order).await? else {
            bail!("{} answered another question", self.owner);
        };
        let (facts, key) = pending.accept(&issued, seen.as_ref())?;
        let held = self.desk.held.keep(facts, &issued, &key)?;
        self.desk.held.keep_head(self.owner, &issued.receipt.head)?;
        Ok(held)
    }

    /// Ask the owner whether a certificate it issued still stands, and check
    /// the answer against the certificate, its root and its log.
    pub async fn verdict(&self, certificate: &[u8]) -> Result<Verdict> {
        let serial = CertificateFacts::read(certificate)?.serial;
        let seen = self.desk.held.head(self.owner)?;
        let question = Question::Find {
            serial,
            seen: seen.as_ref().map_or(0, |head| head.size),
        };
        let Answer::Found(found, revoked) = self.ask(&question).await? else {
            bail!("{} answered another question", self.owner);
        };
        let found: AssetCertificate = *found;
        ensure!(
            found.certificate == certificate,
            "{} issued another certificate with this number",
            self.owner
        );
        let facts = found.check(self.owner, seen.as_ref())?;
        self.desk.held.keep_head(self.owner, &found.receipt.head)?;
        Ok(Verdict { facts, revoked })
    }

    /// Read the owner's whole log, and hold it to its head and to the one we
    /// saw before.
    pub async fn log(&self) -> Result<CheckedLog> {
        let mut lines = Vec::new();
        let head = loop {
            let Answer::Log(page) = self.ask(&Question::Log(lines.len() as u64)).await? else {
                bail!("{} answered another question", self.owner);
            };
            let Some(head) = page.head else {
                break None;
            };
            let got = page.lines.len();
            lines.extend(page.lines);
            ensure!(lines.len() <= MAX_LOG, "the log is too long to read");
            if got == 0 || lines.len() as u64 >= head.size {
                break Some(head);
            }
        };
        let seen = self.desk.held.head(self.owner)?;
        let Some(head) = head else {
            ensure!(seen.is_none(), "the log is empty, but it was not before");
            return Ok(CheckedLog { head: None, lines });
        };
        let key = self.owner_key().await?;
        check_log(&lines, &head, &key)?;
        if let Some(seen) = seen {
            let known = lines.get(..usize::try_from(seen.size)?);
            let known = known.context("the log is shorter than it was before")?;
            check_log(known, &seen, &key).context("the log is not the one it was before")?;
        }
        self.desk.held.keep_head(self.owner, &head)?;
        Ok(CheckedLog {
            head: Some(head),
            lines,
        })
    }

    async fn owner_key(&self) -> Result<Vec<u8>> {
        if self.owner == self.desk.identity.node_id {
            return Ok(self.desk.identity.public_key_bytes().to_vec());
        }
        let network = self
            .network
            .context("this node is running without a network")?;
        let key = network.peer_public_key(self.owner).await;
        key.ok_or_else(|| Why::NotReachable.says(format!("{} is not connected", self.owner)))
    }
}

/// Which connected nodes have an asset with this name, and what they say of it.
pub async fn who_has(network: &NetworkManager, name: &str) -> Vec<(String, Named)> {
    let question = Question::Name(name.to_string());
    let ask = |peer: String| {
        let question = &question;
        async move {
            let answer = network.ask_for_certificate(&peer, question);
            match timeout(NAME_TIMEOUT, answer).await {
                Ok(Ok(Answer::Named(Some(named)))) => Some((peer, named)),
                _ => None,
            }
        }
    };
    let peers = network.authenticated_peer_ids().await;
    let answers = futures::future::join_all(peers.into_iter().map(ask)).await;
    answers.into_iter().flatten().collect()
}

/// What a certificate says of itself, and its DER. Nothing of it is checked.
pub fn read(pem: &str) -> Result<(CertificateFacts, Vec<u8>)> {
    Ok((held::facts(pem)?, held::der(pem)?))
}
