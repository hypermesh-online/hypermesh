// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! A file that a node signed, such as the list of what is in a release.
//!
//! It is signed twice, for two kinds of readers. One has nothing of ours yet: `openssl` checks the
//! signature of the node's root key, which is plain ECDSA. The other has the node's program: it
//! checks a state proof made for this very file, signed with FALCON-1024 by the identity whose hash
//! is the node's id. The same identity proved the root its own when the node began.

use std::path::Path;
use std::time::SystemTime;

use anyhow::{anyhow, ensure, Context, Result};
use hypermesh_lib::{NodeSigner, WireSignedProof};
use serde::{Deserialize, Serialize};
use x509_parser::prelude::{FromDer, X509Certificate};

use super::own_proof::{check_own, prove_own};
use super::root::{Root, ROOT};

const FILE: &str = "hypermesh signed file v1";
const MAX_PROOF_BYTES: usize = 64 * 1024;

/// The two signatures of a file.
pub struct FileSignature {
    /// ECDSA over the file's SHA-256, for `openssl dgst -sha256 -verify`.
    pub signature: Vec<u8>,
    /// For [`check_file`].
    pub proof: Vec<u8>,
}

/// Who signed a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSigner {
    /// The public half of the node's root key, PEM.
    pub root_key: String,
    /// By the signer's clock.
    pub signed: SystemTime,
}

#[derive(Serialize, Deserialize)]
struct FileProof {
    root: Vec<u8>,
    root_proof: WireSignedProof,
    file_proof: WireSignedProof,
}

/// Sign `file` as the node `us`, whose root is in `dir`.
pub async fn sign_file(
    dir: &Path,
    us: &(dyn NodeSigner + Send + Sync),
    file: &[u8],
) -> Result<FileSignature> {
    ensure!(
        is_text(file),
        "only text is signed: sign a list of hashes, as `sha256sum` writes it"
    );
    let root = Root::open(dir, us).await?;
    let proof = FileProof {
        root: root.der.clone(),
        root_proof: root.proof.clone(),
        file_proof: prove_own(us, FILE, file).await?,
    };
    Ok(FileSignature {
        signature: root.sign_text(file)?,
        proof: bincode::serialize(&proof)?,
    })
}

/// Whether the node `signer` signed `file`.
pub fn check_file(file: &[u8], proof: &[u8], signer: &str) -> Result<FileSigner> {
    ensure!(proof.len() <= MAX_PROOF_BYTES, "the proof is too large");
    let proof: FileProof = bincode::deserialize(proof).context("the proof is unreadable")?;
    check_own(&proof.root_proof, signer, ROOT, &proof.root).context("the signer's root")?;
    let state = check_own(&proof.file_proof, signer, FILE, file).context("the file")?;
    let (_, root) = X509Certificate::from_der(&proof.root).map_err(|e| anyhow!("the root: {e}"))?;
    Ok(FileSigner {
        root_key: pem::encode_config(
            &pem::Pem::new("PUBLIC KEY", root.public_key().raw),
            pem::EncodeConfig::new().set_line_ending(pem::LineEnding::LF),
        ),
        signed: state.time_proof.time_verification_timestamp,
    })
}

/// The root key also signs certificates. What is in one is never text, so that nobody can be led to
/// sign one as a file.
fn is_text(file: &[u8]) -> bool {
    std::str::from_utf8(file)
        .is_ok_and(|text| !text.contains(|c: char| c.is_control() && !"\t\r\n".contains(c)))
}

#[cfg(test)]
#[path = "tests/signed_file.rs"]
mod tests;
