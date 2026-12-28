// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The certificate log of one authority: every certificate it issued and every one it revoked, in
//! a file that only grows.
//!
//! Certificates and [proofs](super::tree) are entered as RFC 6962 has it, revocations as a type of
//! entry of our own. Heads are signed with the node's FALCON-1024 identity instead of a log key,
//! so whoever knows the node can check them. A holder who keeps a head notices when an entry that
//! it covers is changed or taken out, a revocation too.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use hypermesh_lib::{replace_file, NodeSigner};
use serde::{Deserialize, Serialize};

use super::tree::{self, Hash};
use crate::ca::asset::CertificateFacts;
use crate::identity::FalconIdentity;

/// Entries in one page: each has up to some 2 KB.
pub const PAGE: usize = 256;
const MAX_REASON: usize = 256;

/// One certificate, as the log keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoggedCertificate {
    /// Milliseconds since 1970.
    pub logged_at: u64,
    /// Whether others may see more of it than its hash.
    pub public: bool,
    /// DER, in base64.
    certificate: String,
}

impl LoggedCertificate {
    /// `certificate` is DER.
    pub fn new(certificate: &[u8], public: bool) -> Self {
        Self {
            logged_at: now().as_millis() as u64,
            public,
            certificate: STANDARD.encode(certificate),
        }
    }

    pub fn der(&self) -> Result<Vec<u8>> {
        let der = STANDARD.decode(&self.certificate);
        der.context("a certificate is not base64")
    }

    /// What the certificate says, which is what the log goes by.
    pub fn facts(&self) -> Result<CertificateFacts> {
        CertificateFacts::read(&self.der()?)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revocation {
    pub serial: String,
    /// Milliseconds since 1970.
    pub at: u64,
    pub reason: String,
}

/// One line of the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Entry {
    Issued(LoggedCertificate),
    Revoked(Revocation),
}

impl Entry {
    fn leaf(&self) -> Result<Hash> {
        Ok(match self {
            Self::Issued(issued) => certificate_leaf(&issued.der()?, issued.logged_at),
            Self::Revoked(revoked) => {
                // A serial number has no space.
                let said = format!("{} {}", revoked.serial, revoked.reason);
                leaf(REVOCATION, revoked.at, said.as_bytes())
            }
        })
    }
}

/// The `LogEntryType` of a certificate in RFC 6962.
const CERTIFICATE: u16 = 0;
/// Ours; RFC 6962 has no entry for a revocation.
const REVOCATION: u16 = 0xff00;

fn certificate_leaf(certificate: &[u8], logged_at: u64) -> Hash {
    leaf(CERTIFICATE, logged_at, certificate)
}

/// The hash of a `MerkleTreeLeaf` of RFC 6962 section 3.4, without extensions.
fn leaf(kind: u16, at: u64, what: &[u8]) -> Hash {
    let mut entry = vec![0, 0];
    entry.extend(at.to_be_bytes());
    entry.extend(kind.to_be_bytes());
    entry.extend(&(what.len() as u32).to_be_bytes()[1..]);
    entry.extend(what);
    entry.extend([0, 0]);
    tree::leaf(&entry)
}

/// What the log was at one time, signed by its node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedHead {
    pub size: u64,
    pub at: u64,
    pub root: Hash,
    pub signature: Vec<u8>,
}

impl SignedHead {
    fn digest(size: u64, at: u64, root: &Hash) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new_derive_key("hypermesh certificate log head v1");
        hasher.update(&size.to_be_bytes()).update(&at.to_be_bytes());
        *hasher.update(root).finalize().as_bytes()
    }

    /// Whether the node with this public key signed it.
    pub fn is_signed_by(&self, public_key: &[u8]) -> bool {
        let digest = Self::digest(self.size, self.at, &self.root);
        FalconIdentity::verify_signature(public_key, &digest, &self.signature).unwrap_or(false)
    }
}

/// Shows that a certificate is in the log, and that the log holds all it held before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub index: u64,
    pub logged_at: u64,
    pub path: Vec<Hash>,
    pub head: SignedHead,
    /// From the size the asker last saw to this head.
    pub growth: Vec<Hash>,
}

impl Receipt {
    /// Whether this shows `certificate` (DER) in the log of the node with `public_key`, which has
    /// only grown since `seen`.
    pub fn check(
        &self,
        certificate: &[u8],
        public_key: &[u8],
        seen: Option<&SignedHead>,
    ) -> Result<()> {
        let head = &self.head;
        ensure!(
            head.is_signed_by(public_key),
            "the log's head is not signed by the authority"
        );
        let leaf = certificate_leaf(certificate, self.logged_at);
        ensure!(
            tree::is_included(leaf, self.index, head.size, &self.path, &head.root),
            "the certificate is not in the authority's log"
        );
        let grown = seen.is_none_or(|old| {
            tree::is_extended((old.size, &old.root), (head.size, &head.root), &self.growth)
        });
        ensure!(grown, "the authority's log is not the one it was before");
        Ok(())
    }
}

/// An entry as others may see it: all of it for a public asset, its hash for any other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLine {
    Public(Entry),
    Hidden(Hash),
}

/// Some entries of a log, and its head.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogPage {
    /// `None` while the log is empty.
    pub head: Option<SignedHead>,
    pub lines: Vec<LogLine>,
}

/// Check a whole log against its head. Whoever has checked it once can hold it to later heads.
pub fn check_log(lines: &[LogLine], head: &SignedHead, public_key: &[u8]) -> Result<()> {
    let leaf = |line: &LogLine| match line {
        LogLine::Hidden(hash) => Ok(*hash),
        LogLine::Public(entry) => entry.leaf(),
    };
    let leaves = lines.iter().map(leaf).collect::<Result<Vec<_>>>()?;
    ensure!(
        head.is_signed_by(public_key),
        "the log's head is not signed by the authority"
    );
    ensure!(
        leaves.len() as u64 == head.size && tree::root(&leaves) == head.root,
        "the log does not hold what its head says"
    );
    Ok(())
}

/// A certificate in the log, and what became of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issued {
    index: usize,
    pub logged_at: u64,
    pub public: bool,
    pub facts: CertificateFacts,
    pub revoked: Option<Revocation>,
}

pub struct CertificateLog {
    file: File,
    head_path: PathBuf,
    head: Option<SignedHead>,
    entries: Vec<Entry>,
    leaves: Vec<Hash>,
    /// By serial number.
    issued: HashMap<String, Issued>,
    signer: Arc<dyn NodeSigner + Send + Sync>,
}

impl CertificateLog {
    /// Open the log in `dir`, or begin one. Fails if what is there is not what was signed.
    pub fn open(dir: &Path, signer: Arc<dyn NodeSigner + Send + Sync>) -> Result<Self> {
        let path = dir.join("log.jsonl");
        let context = || format!("the certificate log {}", path.display());
        let mut options = OpenOptions::new();
        let file = options.read(true).append(true).create(true).open(&path);
        let mut log = Self {
            file: file.with_context(context)?,
            head_path: dir.join("log.head"),
            head: None,
            entries: Vec::new(),
            leaves: Vec::new(),
            issued: HashMap::new(),
            signer,
        };
        log.replay(&path).with_context(context)?;
        log.check_head().with_context(context)?;
        Ok(log)
    }

    fn replay(&mut self, path: &Path) -> Result<()> {
        let written = std::fs::read(path)?;
        // A line without an end was being written when the node stopped. Nobody got its receipt.
        let whole = written
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |at| at + 1);
        if whole < written.len() {
            tracing::warn!(
                "Dropped an unfinished entry at the end of {}",
                path.display()
            );
            self.file.set_len(whole as u64)?;
        }
        let lines = written[..whole].split(|b| *b == b'\n');
        for (nth, line) in lines.enumerate().filter(|(_, line)| !line.is_empty()) {
            let line = serde_json::from_slice(line);
            self.take(line.with_context(|| format!("line {} is unreadable", nth + 1))?)?;
        }
        Ok(())
    }

    fn take(&mut self, entry: Entry) -> Result<()> {
        let leaf = entry.leaf()?;
        match &entry {
            Entry::Issued(issued) => {
                let facts = issued.facts()?;
                let known = Issued {
                    index: self.entries.len(),
                    logged_at: issued.logged_at,
                    public: issued.public,
                    revoked: None,
                    facts,
                };
                self.issued.insert(known.facts.serial.clone(), known);
            }
            Entry::Revoked(revocation) => {
                let issued = self.issued.get_mut(&revocation.serial);
                let issued = issued.context("a certificate was revoked before it was issued")?;
                issued.revoked = Some(revocation.clone());
            }
        }
        self.leaves.push(leaf);
        self.entries.push(entry);
        Ok(())
    }

    /// The head on disk must cover the first entries, up to its size.
    fn check_head(&mut self) -> Result<()> {
        let size = self.leaves.len();
        let Ok(head) = std::fs::read(&self.head_path) else {
            // One entry can be there without: the node stopped before it signed the first head.
            ensure!(size < 2, "its signed head is missing");
            return if size == 0 { Ok(()) } else { self.sign_head() };
        };
        let head: SignedHead = serde_json::from_slice(&head).context("its head is unreadable")?;
        ensure!(
            head.is_signed_by(self.signer.public_key_bytes()),
            "its head is not signed by this node"
        );
        let covered = self.leaves.get(..usize::try_from(head.size)?);
        ensure!(
            covered.is_some_and(|leaves| tree::root(leaves) == head.root),
            "entries were changed or taken out"
        );
        if head.size < size as u64 {
            return self.sign_head();
        }
        self.head = Some(head);
        Ok(())
    }

    /// Add a certificate. When this returns, it is on disk and the head that covers it is signed.
    pub fn append(&mut self, certificate: LoggedCertificate, seen: u64) -> Result<Receipt> {
        self.write(Entry::Issued(certificate))?;
        self.prove(self.leaves.len() - 1, seen)
    }

    /// The certificate with this number, and the proof that it is in the log.
    pub fn receipt(
        &self,
        serial: &str,
        seen: u64,
    ) -> Result<Option<(&LoggedCertificate, Receipt)>> {
        let index = self.issued.get(serial).map(|issued| issued.index);
        let Some((index, Entry::Issued(issued))) = index.map(|i| (i, &self.entries[i])) else {
            return Ok(None);
        };
        Ok(Some((issued, self.prove(index, seen)?)))
    }

    fn prove(&self, index: usize, seen: u64) -> Result<Receipt> {
        let Entry::Issued(issued) = &self.entries[index] else {
            bail!("entry {index} is not a certificate");
        };
        Ok(Receipt {
            index: index as u64,
            logged_at: issued.logged_at,
            path: tree::inclusion(&self.leaves, index),
            head: self.head.clone().context("the log has no signed head")?,
            growth: tree::consistency(&self.leaves, usize::try_from(seen)?),
        })
    }

    /// Up to [`PAGE`] entries from `from` on.
    pub fn page(&self, from: u64) -> LogPage {
        let from = usize::try_from(from).unwrap_or(usize::MAX);
        let entries = self.entries.iter().zip(&self.leaves).skip(from).take(PAGE);
        let public = |entry: &Entry| match entry {
            Entry::Issued(issued) => issued.public,
            Entry::Revoked(revoked) => self.issued.get(&revoked.serial).is_some_and(|i| i.public),
        };
        let line = |(entry, leaf): (&Entry, &Hash)| match public(entry) {
            true => LogLine::Public(entry.clone()),
            false => LogLine::Hidden(*leaf),
        };
        LogPage {
            head: self.head.clone(),
            lines: entries.map(line).collect(),
        }
    }

    pub fn revoke(&mut self, serial: &str, reason: &str) -> Result<()> {
        let issued = self.issued.get(serial);
        let issued = issued.with_context(|| format!("this node issued no certificate {serial}"))?;
        ensure!(
            issued.revoked.is_none(),
            "certificate {serial} is revoked already"
        );
        ensure!(reason.len() <= MAX_REASON, "the reason is too long");
        self.write(Entry::Revoked(Revocation {
            serial: serial.into(),
            at: now().as_millis() as u64,
            reason: reason.into(),
        }))
    }

    /// Add an entry to the file, and sign the head that covers it.
    fn write(&mut self, entry: Entry) -> Result<()> {
        let mut bytes = serde_json::to_vec(&entry)?;
        bytes.push(b'\n');
        let end = self.file.seek(std::io::SeekFrom::End(0))?;
        let written = self
            .file
            .write_all(&bytes)
            .and_then(|()| self.file.sync_data());
        if let Err(e) = written {
            // Half an entry would make the next one unreadable.
            self.file.set_len(end)?;
            return Err(e).context("write to the certificate log");
        }
        self.take(entry)?;
        self.sign_head()
    }

    fn sign_head(&mut self) -> Result<()> {
        let (size, at) = (self.leaves.len() as u64, now().as_millis() as u64);
        let root = tree::root(&self.leaves);
        let signature = self.signer.sign(&SignedHead::digest(size, at, &root))?;
        let head = SignedHead {
            size,
            at,
            root,
            signature,
        };
        replace_file(&self.head_path, &serde_json::to_vec(&head)?)?;
        self.head = Some(head);
        Ok(())
    }

    /// Every certificate this node issued, in no order.
    pub fn issued(&self) -> impl Iterator<Item = &Issued> {
        self.issued.values()
    }

    pub fn get(&self, serial: &str) -> Option<&Issued> {
        self.issued.get(serial)
    }
}

pub(crate) fn now() -> std::time::Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "tests/log.rs"]
mod tests;
