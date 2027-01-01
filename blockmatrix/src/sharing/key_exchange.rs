// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Handing the key of an asset to another node.
//!
//! ```text
//! recipient -> owner   KeyRequest   an ML-KEM-1024 key made for this exchange
//! owner -> recipient   KeyGrant     the asset key and record sealed to it, and for how long
//! ```
//!
//! With the key come the asset's record, which is what the owner's chain says
//! about it, and who keeps which of its shards. Nobody else is told any of that,
//! so the recipient goes straight to those nodes and need not ask around.
//!
//! Each side signs with its FALCON-1024 identity, and each signature covers
//! the asset, both nodes and the one-time key. The recipient destroys that
//! key's secret half on opening the grant. Recorded traffic therefore stays
//! closed even to someone who later gets hold of either node's identity.

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use anyhow::{anyhow, ensure, Context, Result};
use aws_lc_rs::kem::{Ciphertext, DecapsulationKey, EncapsulationKey, ML_KEM_1024};
use hypermesh_lib::NodeSigner;
use serde::{Deserialize, Serialize};

use crate::assets::pipeline::DecryptionKey;
use crate::blockchain::PresentedAssetChain;
use crate::identity::FalconIdentity;

/// A node asks the owner of an asset for its key.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyRequest {
    pub asset_id: String,
    pub owner: String,
    pub recipient: String,
    #[serde(with = "crate::text_bytes")]
    one_time_key: Vec<u8>,
    #[serde(with = "crate::text_bytes")]
    signature: Vec<u8>,
}

/// The asset key, sealed to the one-time key of one [`KeyRequest`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyGrant {
    /// How long the recipient may use the key, counted from its arrival. A
    /// duration, because the two clocks need not agree.
    pub valid_secs: u64,
    #[serde(with = "crate::text_bytes")]
    kem_ciphertext: Vec<u8>,
    #[serde(with = "crate::text_bytes")]
    sealed_key: Vec<u8>,
    #[serde(with = "crate::text_bytes")]
    signature: Vec<u8>,
}

/// What a [`KeyGrant`] holds.
pub struct Handed {
    pub key: DecryptionKey,
    pub record: Option<PresentedAssetChain>,
    /// The node that keeps each shard besides the owner, in the order of the shard map.
    pub kept_by: Vec<Option<String>>,
}

/// What the owner answers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum KeyReply {
    Granted(KeyGrant),
    Refused(String),
}

/// A request waiting for its grant, with the secret half of its one-time key.
pub struct PendingKey {
    request: KeyRequest,
    secret: DecapsulationKey,
}

impl PendingKey {
    pub fn create(us: &FalconIdentity, owner: &str, asset_id: &str) -> Result<Self> {
        let secret = DecapsulationKey::generate(&ML_KEM_1024).context("make a one-time key")?;
        let public = secret.encapsulation_key().and_then(|key| {
            let bytes = key.key_bytes()?;
            Ok(bytes.as_ref().to_vec())
        });
        let mut request = KeyRequest {
            asset_id: asset_id.to_string(),
            owner: owner.to_string(),
            recipient: us.node_id.clone(),
            one_time_key: public.context("make a one-time key")?,
            signature: Vec::new(),
        };
        request.signature = NodeSigner::sign(us, &request.digest())?;
        Ok(Self { request, secret })
    }

    pub fn request(&self) -> &KeyRequest {
        &self.request
    }

    /// Open the grant. This consumes the one-time key, whatever comes of it.
    pub fn open(self, grant: &KeyGrant, owner_pubkey: &[u8]) -> Result<Handed> {
        let request = self.request.digest();
        ensure!(
            is_signed(owner_pubkey, &grant.digest(&request), &grant.signature),
            "the key was not handed over by the asset's owner"
        );
        let shared = self
            .secret
            .decapsulate(Ciphertext::from(grant.kem_ciphertext.as_slice()))
            .map_err(|_| anyhow!("the grant was not made for this request"))?;
        let opened = cipher(shared.as_ref(), &request)
            .decrypt(&Nonce::default(), payload(&grant.sealed_key, &request))
            .map_err(|_| anyhow!("the grant was not made for this request"))?;
        let (key, record, kept_by): (_, Vec<u8>, _) =
            bincode::deserialize(&opened).context("read the asset key")?;
        let record = serde_json::from_slice(&record).context("read the asset's record")?;
        Ok(Handed {
            key,
            record,
            kept_by,
        })
    }
}

impl KeyRequest {
    /// Whether the node that holds `recipient_pubkey` made this request.
    pub fn is_signed_by(&self, recipient_pubkey: &[u8]) -> bool {
        is_signed(recipient_pubkey, &self.digest(), &self.signature)
    }

    fn digest(&self) -> [u8; 32] {
        digest(
            "HYPERMESH asset key request 1",
            &[
                self.asset_id.as_bytes(),
                self.owner.as_bytes(),
                self.recipient.as_bytes(),
                &self.one_time_key,
            ],
        )
    }
}

impl KeyGrant {
    /// Seal what is `handed` over to the one-time key in `request`.
    pub fn issue(
        us: &FalconIdentity,
        request: &KeyRequest,
        handed: &Handed,
        valid_secs: u64,
    ) -> Result<Self> {
        // The record is JSON, as on disk and wherever else it travels.
        let record = serde_json::to_vec(&handed.record)?;
        let contents = (&handed.key, record, &handed.kept_by);
        let contents = bincode::serialize(&contents)?;
        let one_time_key = EncapsulationKey::new(&ML_KEM_1024, &request.one_time_key)
            .map_err(|_| anyhow!("the request carries no usable one-time key"))?;
        let (kem_ciphertext, shared) = one_time_key.encapsulate().context("seal the asset key")?;
        let request = request.digest();
        // The shared secret is new for every grant, so one nonce is enough.
        let sealed_key = cipher(shared.as_ref(), &request)
            .encrypt(&Nonce::default(), payload(&contents, &request))
            .map_err(|_| anyhow!("seal the asset key"))?;
        let mut grant = Self {
            valid_secs,
            kem_ciphertext: kem_ciphertext.as_ref().to_vec(),
            sealed_key,
            signature: Vec::new(),
        };
        grant.signature = NodeSigner::sign(us, &grant.digest(&request))?;
        Ok(grant)
    }

    fn digest(&self, request: &[u8; 32]) -> [u8; 32] {
        digest(
            "HYPERMESH asset key grant 1",
            &[
                request,
                &self.valid_secs.to_le_bytes(),
                &self.kem_ciphertext,
                &self.sealed_key,
            ],
        )
    }
}

/// Hash `fields`, each with its length, so that none can run into the next.
fn digest(context: &str, fields: &[&[u8]]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new_derive_key(context);
    for field in fields {
        hasher.update(&(field.len() as u64).to_le_bytes());
        hasher.update(field);
    }
    *hasher.finalize().as_bytes()
}

fn is_signed(pubkey: &[u8], digest: &[u8; 32], signature: &[u8]) -> bool {
    FalconIdentity::verify_signature(pubkey, digest, signature).unwrap_or(false)
}

fn cipher(shared_secret: &[u8], request: &[u8; 32]) -> Aes256Gcm {
    let key = digest("HYPERMESH asset key seal 1", &[shared_secret, request]);
    Aes256Gcm::new(&key.into())
}

fn payload<'a>(msg: &'a [u8], request: &'a [u8; 32]) -> Payload<'a, 'a> {
    Payload { msg, aad: request }
}

#[cfg(test)]
#[path = "tests/key_exchange.rs"]
mod tests;
