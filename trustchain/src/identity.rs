// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The keys that make a node: one to sign with, one to encrypt for it (Kyber-1024).
//!
//! The node's id is the hash of its first signing key. The signing key can be changed
//! ([`FalconIdentity::change_key`]): the old one names the new one, and the node stays the same
//! node ([`hypermesh_lib::sign`]). The encryption key stays; the node's stored files depend on it.

use anyhow::{anyhow, Context, Result};
use hypermesh_lib::sign::{self, Algorithm, SigningKey};
use hypermesh_lib::{replace_file, NodeEncryptor, NodeId, NodeSigner};
use pqcrypto_kyber::kyber1024;
use pqcrypto_traits::kem::{
    Ciphertext as KemCiphertext, PublicKey as KemPublicKey, SecretKey as KemSecretKey, SharedSecret,
};
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::path::Path;
use tracing::info;
use zeroize::Zeroizing;

/// The first signing key, in two files.
const FIRST_PUBLIC: &str = "falcon_pubkey.der";
const FIRST_SECRET: &str = "falcon_secretkey.der";
/// One that followed: the public key and the secret one, a line of hex each. In one file, so that a
/// crash during the change leaves the old key or the new one, whole.
const CHANGED: &str = "signing_key";
const KYBER_PUBLIC: &str = "kyber_pubkey.der";
const KYBER_SECRET: &str = "kyber_secretkey.der";

/// The keys of a node.
pub struct FalconIdentity {
    /// The public signing key, with the ones before it if it was changed.
    pub public_key: Vec<u8>,
    signing_key: SigningKey,
    pub kyber_public_key: Vec<u8>,
    kyber_secret_key: Zeroizing<Vec<u8>>,
    pub node_id: String,
}

impl FalconIdentity {
    pub fn generate() -> Self {
        Self::of(SigningKey::generate(), new_kyber())
    }

    fn of(signing_key: SigningKey, kyber: (Vec<u8>, Zeroizing<Vec<u8>>)) -> Self {
        Self {
            public_key: signing_key.public_key().to_vec(),
            node_id: NodeId::from_public_key(signing_key.public_key()).to_hex(),
            signing_key,
            kyber_public_key: kyber.0,
            kyber_secret_key: kyber.1,
        }
    }

    /// The identity in `folder`, or a new one that is kept there.
    pub fn load_or_create(folder: &Path) -> Result<Self> {
        hypermesh_lib::private_dir(folder).map_err(|e| {
            anyhow!(
                "The folder with the node's keys, {}, cannot be closed to other users: {e}",
                folder.display()
            )
        })?;
        let context = || format!("the node's keys in {}", folder.display());
        let signing_key = match kept_signing_key(folder).with_context(context)? {
            Some(key) => key,
            None => {
                info!("New identity in {}", folder.display());
                let key = SigningKey::generate();
                replace_file(&folder.join(FIRST_PUBLIC), key.public_key())?;
                replace_file(&folder.join(FIRST_SECRET), key.secret_bytes())?;
                key
            }
        };
        let kyber = match kept_kyber(folder).with_context(context)? {
            Some(kyber) => kyber,
            None => {
                let kyber = new_kyber();
                replace_file(&folder.join(KYBER_PUBLIC), &kyber.0)?;
                replace_file(&folder.join(KYBER_SECRET), &kyber.1)?;
                kyber
            }
        };
        Ok(Self::of(signing_key, kyber))
    }

    /// Give the node in `folder` a new signing key, and forget the old one. The node must not run.
    pub fn change_key(folder: &Path, algorithm: Algorithm) -> Result<Self> {
        let old = kept_signing_key(folder)?
            .with_context(|| format!("there is no node's key in {}", folder.display()))?;
        let new = old.successor(algorithm)?;
        let secret = Zeroizing::new(hex::encode(new.secret_bytes()));
        let public = hex::encode(new.public_key());
        let both = Zeroizing::new(format!("{public}\n{}\n", *secret));
        replace_file(&folder.join(CHANGED), both.as_bytes())?;
        forget_first_key(folder)?;
        Self::load_or_create(folder)
    }

    /// The secret signing key.
    pub fn secret_key_bytes(&self) -> &[u8] {
        self.signing_key.secret_bytes()
    }

    /// Return the raw Kyber secret key bytes.
    pub fn kyber_secret_key_bytes(&self) -> &[u8] {
        &self.kyber_secret_key
    }
}

/// The two public keys of the node whose identity is in `folder`: to check its signatures, and to
/// encrypt for it.
pub fn public_keys(folder: &Path) -> Result<(Vec<u8>, Vec<u8>)> {
    let missing = |name: &str| format!("{} is missing", folder.join(name).display());
    let signing = match read(folder, CHANGED)? {
        Some(changed) => two_lines(&changed)?.0,
        None => read(folder, FIRST_PUBLIC)?
            .with_context(|| missing(FIRST_PUBLIC))?
            .to_vec(),
    };
    let kyber = read(folder, KYBER_PUBLIC)?.with_context(|| missing(KYBER_PUBLIC))?;
    Ok((signing, kyber.to_vec()))
}

fn kept_signing_key(folder: &Path) -> Result<Option<SigningKey>> {
    let (public, mut secret) = if let Some(changed) = read(folder, CHANGED)? {
        // The change was made; it may have been cut off before the old key was gone.
        forget_first_key(folder)?;
        two_lines(&changed)?
    } else {
        match (read(folder, FIRST_PUBLIC)?, read(folder, FIRST_SECRET)?) {
            (Some(public), Some(secret)) => (public.to_vec(), secret),
            _ => return Ok(None),
        }
    };
    let key = SigningKey::from_parts(public, std::mem::take(&mut *secret))?;
    Ok(Some(key))
}

fn kept_kyber(folder: &Path) -> Result<Option<(Vec<u8>, Zeroizing<Vec<u8>>)>> {
    let (Some(public), Some(secret)) = (read(folder, KYBER_PUBLIC)?, read(folder, KYBER_SECRET)?)
    else {
        return Ok(None);
    };
    kyber1024::PublicKey::from_bytes(&public).map_err(|e| anyhow!("{KYBER_PUBLIC}: {e}"))?;
    kyber1024::SecretKey::from_bytes(&secret).map_err(|e| anyhow!("{KYBER_SECRET}: {e}"))?;
    Ok(Some((public.to_vec(), secret)))
}

fn new_kyber() -> (Vec<u8>, Zeroizing<Vec<u8>>) {
    let (public, secret) = kyber1024::keypair();
    let secret = Zeroizing::new(secret.as_bytes().to_vec());
    (public.as_bytes().to_vec(), secret)
}

fn read(folder: &Path, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
    match std::fs::read(folder.join(name)) {
        Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("read {}", folder.join(name).display())),
    }
}

fn two_lines(changed: &[u8]) -> Result<(Vec<u8>, Zeroizing<Vec<u8>>)> {
    let mut lines = changed.split(|byte| *byte == b'\n').map(hex::decode);
    match (lines.next(), lines.next()) {
        (Some(Ok(public)), Some(Ok(secret))) => Ok((public, Zeroizing::new(secret))),
        _ => Err(anyhow!("{CHANGED} is damaged")),
    }
}

fn forget_first_key(folder: &Path) -> Result<()> {
    for name in [FIRST_SECRET, FIRST_PUBLIC] {
        match std::fs::remove_file(folder.join(name)) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("remove {}", folder.join(name).display()))
            }
            _ => {}
        }
    }
    Ok(())
}

/// A change of a node's key, as the node's own chain records it. The public key itself holds all
/// that others need to check the change.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyRotationEntry {
    /// The hash of the public key before.
    pub old_pubkey_hash: [u8; 32],
    /// The public key after: the one before, the next one, and `rotation_signature`.
    pub new_pubkey: Vec<u8>,
    /// The encryption key, which stays.
    pub new_kyber_pubkey: Vec<u8>,
    /// By the key before.
    pub rotation_signature: Vec<u8>,
    /// The block that records it.
    pub block_index: u64,
    pub reason: KeyRotationReason,
}

impl KeyRotationEntry {
    pub fn of(change: &sign::Change<'_>, kyber_public_key: &[u8], block_index: u64) -> Self {
        Self {
            old_pubkey_hash: *blake3::hash(change.before).as_bytes(),
            new_pubkey: change.after.to_vec(),
            new_kyber_pubkey: kyber_public_key.to_vec(),
            rotation_signature: change.signature.to_vec(),
            block_index,
            reason: if change.is_of_algorithm() {
                KeyRotationReason::Upgrade
            } else {
                KeyRotationReason::Scheduled
            },
        }
    }
}

/// Reason for a key rotation event.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum KeyRotationReason {
    /// Periodic scheduled rotation.
    Scheduled,
    /// Key compromise detected.
    Compromise,
    /// Cryptographic upgrade.
    Upgrade,
    /// Recovery from lost key material.
    Recovery,
}

impl NodeEncryptor for FalconIdentity {
    fn encryption_public_key(&self) -> &[u8] {
        &self.kyber_public_key
    }

    fn decapsulate(&self, kem_ciphertext: &[u8]) -> Result<Vec<u8>> {
        let sk = kyber1024::SecretKey::from_bytes(&self.kyber_secret_key)
            .map_err(|e| anyhow!("Invalid Kyber secret key: {e}"))?;
        let ct = kyber1024::Ciphertext::from_bytes(kem_ciphertext)
            .map_err(|e| anyhow!("Invalid Kyber KEM ciphertext: {e}"))?;
        let shared_secret = kyber1024::decapsulate(&ct, &sk);
        Ok(shared_secret.as_bytes().to_vec())
    }
}

impl NodeSigner for FalconIdentity {
    fn node_id(&self) -> &str {
        &self.node_id
    }

    fn public_key_bytes(&self) -> &[u8] {
        &self.public_key
    }

    fn sign(&self, data: &[u8]) -> Result<Vec<u8>> {
        Ok(self.signing_key.sign(data)?)
    }

    fn verify_signature(pubkey: &[u8], data: &[u8], signature: &[u8]) -> Result<bool> {
        match sign::check(pubkey, data, signature) {
            Ok(()) => Ok(true),
            Err(sign::SignatureError::Wrong) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
#[path = "tests/identity.rs"]
mod tests;
