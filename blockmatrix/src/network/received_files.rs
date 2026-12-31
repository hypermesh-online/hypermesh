// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The asset chains received from peers, kept on disk.
//!
//! They let a node go on serving an asset's shards after a restart, when the
//! asset's owner may be gone.

use anyhow::Result;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tokio::sync::Mutex;
use tracing::warn;

use super::chain_question::ChainHead;
use crate::blockchain::{NodeBlockchain, PresentedAssetChain};
use crate::persistence::replace_file;

/// One file per asset: `<dir>/<asset hash>.json`.
pub struct ReceivedChainFiles {
    dir: PathBuf,
    /// Entries on disk, by asset.
    saved: Mutex<HashMap<[u8; 32], usize>>,
}

impl ReceivedChainFiles {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            saved: Mutex::default(),
        }
    }

    /// Hand every kept chain to `blockchain`, which verifies it again.
    pub async fn load(&self, blockchain: &NodeBlockchain) {
        let Ok(files) = std::fs::read_dir(&self.dir) else {
            return; // Nothing was ever received.
        };
        for path in files.flatten().map(|file| file.path()) {
            if path.extension().is_none_or(|kind| kind != "json") {
                continue;
            }
            match read_chain(&path) {
                Ok(chain) => {
                    let (asset, entries) = (chain.asset_hash, chain.len());
                    // A refusal is logged by the chain itself.
                    if blockchain.accept_asset_chain(chain).await.is_ok() {
                        self.saved.lock().await.insert(asset, entries);
                    }
                }
                Err(e) => warn!("Skipped received chain {}: {e:#}", path.display()),
            }
        }
    }

    /// Write the chain `blockchain` received for `asset`, unless the copy on
    /// disk is as long.
    pub async fn keep(&self, blockchain: &NodeBlockchain, asset: [u8; 32]) -> Result<()> {
        // Held throughout, so that a shorter chain cannot replace a longer one.
        let mut saved = self.saved.lock().await;
        let Some(lineage) = blockchain.received_asset_lineage(&asset).await else {
            return Ok(()); // This node has since registered the asset itself.
        };
        let entries = lineage.entries.len();
        if saved.get(&asset) == Some(&entries) {
            return Ok(());
        }
        let chain = PresentedAssetChain::new(asset, lineage.entries);
        let path = self.dir.join(format!("{}.json", hex::encode(asset)));
        replace_file(&path, &serde_json::to_vec(&chain)?)?;
        saved.insert(asset, entries);
        Ok(())
    }

    /// Whether `chain` was received up to its newest entry, and is on disk.
    pub(super) async fn has(&self, blockchain: &NodeBlockchain, chain: &ChainHead) -> bool {
        let Some(entries) = self.saved.lock().await.get(&chain.asset).copied() else {
            return false;
        };
        let received = blockchain.received_asset_lineage(&chain.asset).await;
        received.is_some_and(|it| {
            let newest = it.entries.last().map(|entry| entry.proof_hash);
            it.entries.len() == entries && newest == Some(chain.newest)
        })
    }
}

fn read_chain(path: &Path) -> Result<PresentedAssetChain> {
    Ok(serde_json::from_slice(&std::fs::read(path)?)?)
}

#[cfg(test)]
#[path = "tests/received_files.rs"]
mod tests;
