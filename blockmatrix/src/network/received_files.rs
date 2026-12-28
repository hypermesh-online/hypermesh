// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The asset chains received from peers, kept on disk.
//!
//! They let a node go on serving an asset's shards after a restart, when the
//! asset's owner may be gone.

use anyhow::Result;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tracing::warn;

use crate::blockchain::{NodeBlockchain, PresentedAssetChain};
use crate::persistence::replace_file;

/// One file per asset: `<dir>/<asset hash>.json`.
pub struct ReceivedChainFiles {
    dir: PathBuf,
    /// Entries on disk, by asset.
    saved: HashMap<[u8; 32], usize>,
}

impl ReceivedChainFiles {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            saved: HashMap::new(),
        }
    }

    /// Hand every kept chain to `blockchain`, which verifies it again.
    pub async fn load(&mut self, blockchain: &NodeBlockchain) {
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
                        self.saved.insert(asset, entries);
                    }
                }
                Err(e) => warn!("Skipped received chain {}: {e:#}", path.display()),
            }
        }
    }

    /// Write the chains that are new or longer than the copy on disk.
    pub async fn save(&mut self, blockchain: &NodeBlockchain) -> Result<()> {
        for asset in blockchain.received_asset_hashes().await {
            let Some(lineage) = blockchain.received_asset_lineage(&asset).await else {
                continue; // This node has since registered the asset itself.
            };
            let entries = lineage.entries.len();
            if self.saved.get(&asset) == Some(&entries) {
                continue;
            }
            let chain = PresentedAssetChain::new(asset, lineage.entries);
            let path = self.dir.join(format!("{}.json", hex::encode(asset)));
            replace_file(&path, &serde_json::to_vec(&chain)?)?;
            self.saved.insert(asset, entries);
        }
        Ok(())
    }
}

fn read_chain(path: &Path) -> Result<PresentedAssetChain> {
    Ok(serde_json::from_slice(&std::fs::read(path)?)?)
}

#[cfg(test)]
#[path = "tests/received_files.rs"]
mod tests;
