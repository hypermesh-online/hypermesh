// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What a node says about an exchange, signed.

use anyhow::{bail, ensure, Context, Result};
use hypermesh_lib::NodeSigner;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The largest statement a node reads.
const LARGEST: usize = 8 * 1024;
const DOMAIN: &str = "hypermesh caesar statement v1";

/// Whether a signature is by the holder of a public key: key, signed bytes, signature. A node has it
/// from [`NodeSigner::verify_signature`].
pub type SignatureCheck = fn(&[u8], &[u8], &[u8]) -> Result<bool>;

/// JSON text, and its author's signature over exactly that text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Statement {
    pub text: String,
    /// The author's FALCON-1024 public key, whose hash is the author's node id.
    #[serde(with = "hex")]
    key: Vec<u8>,
    #[serde(with = "hex")]
    signature: Vec<u8>,
}

impl Statement {
    /// Say `what`, as the node that `signer` is.
    pub fn sign(what: &impl Serialize, signer: &dyn NodeSigner) -> Result<Self> {
        let text = serde_json::to_string(what).context("write a statement")?;
        ensure!(text.len() <= LARGEST, "the statement is too long");
        Ok(Self {
            signature: signer.sign(&digest(&text))?,
            key: signer.public_key_bytes().to_vec(),
            text,
        })
    }

    /// The node that says it. Whether it did is for [`Self::read`] to find out.
    pub fn author(&self) -> String {
        hypermesh_lib::NodeId::from_public_key(&self.key).to_hex()
    }

    /// What it says, if `author` signed it.
    pub fn read<T: DeserializeOwned>(&self, author: &str, check: SignatureCheck) -> Result<T> {
        ensure!(self.text.len() <= LARGEST, "the statement is too long");
        ensure!(self.author() == author, "the statement is not by {author}");
        if !check(&self.key, &digest(&self.text), &self.signature)? {
            bail!("the signature under the statement is wrong");
        }
        serde_json::from_str(&self.text).context("the statement is unreadable")
    }

    /// The exchange it is about, by its own word.
    pub fn about(&self) -> Result<String> {
        #[derive(Deserialize)]
        struct About {
            request: String,
        }
        ensure!(self.text.len() <= LARGEST, "the statement is too long");
        let about: About =
            serde_json::from_str(&self.text).context("the statement is unreadable")?;
        Ok(about.request)
    }

    /// Its hash, by which a later statement refers to it.
    pub fn id(&self) -> String {
        blake3::hash(self.text.as_bytes()).to_hex().to_string()
    }
}

fn digest(text: &str) -> [u8; 32] {
    blake3::derive_key(DOMAIN, text.as_bytes())
}
