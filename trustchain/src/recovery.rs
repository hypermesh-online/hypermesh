// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The secret with which an owner can later prove that a node was theirs, after its keys are lost.
//!
//! The node's chain carries a commitment to it from the first block on. Nothing asks for the
//! secret yet: there is no command that recovers an identity.

use anyhow::{Context, Result};
use hkdf::Hkdf;
use sha2::Sha512;
use std::path::Path;

/// File in the identity folder that holds the secret.
pub const RECOVERY_SECRET_FILE: &str = "recovery_secret";

/// The node's recovery secret: 256 random bits in hex, made once and kept in `identity_dir`.
/// The flag says whether it was made by this call.
pub fn recovery_secret(identity_dir: &Path) -> Result<(String, bool)> {
    let path = identity_dir.join(RECOVERY_SECRET_FILE);
    if path.exists() {
        let secret = std::fs::read_to_string(&path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        let secret = secret.trim().to_string();
        anyhow::ensure!(!secret.is_empty(), "{} is empty", path.display());
        return Ok((secret, false));
    }
    hypermesh_lib::private_dir(identity_dir)?;
    let secret = hex::encode(rand::random::<[u8; 32]>());
    std::fs::write(&path, format!("{secret}\n"))
        .with_context(|| format!("cannot write {}", path.display()))?;
    Ok((secret, true))
}

/// What the chain carries instead of the secret: HKDF-SHA512 and BLAKE3 over it, bound to the node.
pub fn compute_recovery_commitment(secret: &str, node_id: &str) -> Result<[u8; 32]> {
    let mut key = [0u8; 32];
    Hkdf::<Sha512>::new(Some(node_id.as_bytes()), secret.as_bytes())
        .expand(b"hypermesh-recovery-v1", &mut key)
        .map_err(|e| anyhow::anyhow!("recovery commitment: {e}"))?;
    Ok(*blake3::hash(&key).as_bytes())
}

#[cfg(test)]
#[path = "tests/recovery.rs"]
mod tests;
