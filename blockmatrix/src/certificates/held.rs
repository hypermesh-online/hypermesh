// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The certificates this node holds, each in a folder that a TLS server can
//! read from, and the last log head it saw of each owner.

use std::path::PathBuf;

use anyhow::{Context, Result};
use hypermesh_lib::replace_file;
use serde::Serialize;
use trustchain::ca::asset::{AssetCertificate, CertificateFacts};
use trustchain::ct::log::SignedHead;

use crate::sharing::shard_files::file_name;

pub struct HeldCertificates {
    folder: PathBuf,
}

/// A certificate on disk, and what it says.
#[derive(Debug, Clone, Serialize)]
pub struct HeldCertificate {
    #[serde(flatten)]
    pub facts: CertificateFacts,
    pub certificate_file: PathBuf,
    pub key_file: PathBuf,
    /// The owner's root: what a client has to trust.
    pub root_file: PathBuf,
}

impl HeldCertificates {
    /// `folder` must be closed to other users: it holds private keys.
    pub(super) fn in_folder(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub(super) fn keep(
        &self,
        facts: CertificateFacts,
        issued: &AssetCertificate,
        key: &str,
    ) -> Result<HeldCertificate> {
        let held = self.files(facts)?;
        replace_file(&held.key_file, key.as_bytes())?;
        replace_file(&held.root_file, pem(&issued.root).as_bytes())?;
        // Last, because `list` goes by it.
        replace_file(&held.certificate_file, pem(&issued.certificate).as_bytes())?;
        Ok(held)
    }

    fn files(&self, facts: CertificateFacts) -> Result<HeldCertificate> {
        let folder = self.folder.join(file_name(&facts.serial)?);
        Ok(HeldCertificate {
            facts,
            certificate_file: folder.join("certificate.pem"),
            key_file: folder.join("key.pem"),
            root_file: folder.join("root.pem"),
        })
    }

    /// Every certificate this node holds, expired ones too.
    pub fn list(&self) -> Result<Vec<HeldCertificate>> {
        let mut held = Vec::new();
        for folder in std::fs::read_dir(&self.folder)? {
            let file = folder?.path().join("certificate.pem");
            if file.exists() {
                let read = std::fs::read_to_string(&file)?;
                let facts = facts(&read).with_context(|| file.display().to_string())?;
                held.push(self.files(facts)?);
            }
        }
        held.sort_by_key(|held| held.facts.not_before);
        Ok(held)
    }

    /// The last head we saw of `owner`'s log.
    pub(super) fn head(&self, owner: &str) -> Result<Option<SignedHead>> {
        let file = self.head_file(owner)?;
        if !file.exists() {
            return Ok(None);
        }
        let head = std::fs::read(&file)?;
        let head = serde_json::from_slice(&head).with_context(|| file.display().to_string())?;
        Ok(Some(head))
    }

    pub(super) fn keep_head(&self, owner: &str, head: &SignedHead) -> Result<()> {
        replace_file(&self.head_file(owner)?, &serde_json::to_vec(head)?)
    }

    fn head_file(&self, owner: &str) -> Result<PathBuf> {
        Ok(self.folder.join("heads").join(file_name(owner)?))
    }
}

fn pem(der: &[u8]) -> String {
    pem::encode(&pem::Pem::new("CERTIFICATE", der))
}

/// The DER of the first certificate in `text`.
pub(super) fn der(text: &str) -> Result<Vec<u8>> {
    let pem = pem::parse(text).context("this is not a certificate in PEM form")?;
    anyhow::ensure!(
        pem.tag() == "CERTIFICATE",
        "this is a {}, not a certificate",
        pem.tag()
    );
    Ok(pem.into_contents())
}

pub(super) fn facts(text: &str) -> Result<CertificateFacts> {
    CertificateFacts::read(&der(text)?)
}
