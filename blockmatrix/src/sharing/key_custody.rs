// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The node's own keys, and the asset keys wrapped for them.

use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};

use super::key_wrap::KeyEnvelope;
use crate::assets::pipeline::DecryptionKey;
use crate::identity::FalconIdentity;

/// Opens and seals asset keys for one node.
#[derive(Debug, Clone)]
pub struct KeyCustody {
    identity_dir: PathBuf,
    /// Until 2026-12 the daemon wrapped stored assets for a second identity
    /// kept here, not for the one it presents to peers. Read only, so assets
    /// stored then stay readable.
    former_identity_dir: PathBuf,
}

impl KeyCustody {
    pub fn new(data_dir: &Path, node_id: &str) -> Self {
        Self {
            identity_dir: crate::bootstrap::identity_dir(data_dir),
            former_identity_dir: crate::bootstrap::identity_dir(&data_dir.join(node_id)),
        }
    }

    /// The identity this node presents to its peers.
    pub fn identity(&self) -> Result<FalconIdentity> {
        FalconIdentity::load_or_create(&self.identity_dir)
    }

    /// Wrap an asset key for this node.
    pub fn seal(&self, key: &DecryptionKey) -> Result<KeyEnvelope> {
        Ok(KeyEnvelope::wrap_for(
            key,
            &self.identity()?.kyber_public_key,
        )?)
    }

    /// Unwrap an asset key that was wrapped for this node.
    pub fn open(&self, envelope: &KeyEnvelope) -> Result<DecryptionKey> {
        let current = envelope.unwrap_with(self.identity()?.kyber_secret_key_bytes());
        let refused = match current {
            Ok(key) => return Ok(key),
            Err(e) => e,
        };
        if self
            .former_identity_dir
            .join("kyber_secretkey.der")
            .exists()
        {
            let former = FalconIdentity::load_or_create(&self.former_identity_dir)?;
            if let Ok(key) = envelope.unwrap_with(former.kyber_secret_key_bytes()) {
                return Ok(key);
            }
        }
        Err(anyhow!(
            "the asset key is not wrapped for this node: {refused}"
        ))
    }
}

#[cfg(test)]
#[path = "tests/key_custody.rs"]
mod tests;
