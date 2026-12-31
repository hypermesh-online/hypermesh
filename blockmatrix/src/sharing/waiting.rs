// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Invites to nodes that were not there when an asset was shared with them. They are kept over a
//! restart, and delivered once the node is linked to this one.

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

use super::shard_files::file_name;
use crate::network::message_handlers::TAG_SHARE_INVITE;
use crate::network::NetworkManager;
use crate::persistence::replace_file;

const LOOKS_EVERY: Duration = Duration::from_secs(3);
/// Who refuses one, because its inbox is full for example, is asked again after this.
const TRIES_AGAIN_AFTER: Duration = Duration::from_secs(60);

/// One file per invite, `<dir>/<node>/<asset>`, as it travels.
#[derive(Debug, Clone)]
pub struct WaitingInvites {
    dir: PathBuf,
}

impl WaitingInvites {
    pub fn in_data_dir(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join("waiting_invites"),
        }
    }

    /// Keep the invite to `asset_id` for `node`, in place of an earlier one.
    pub fn keep(&self, node: &str, asset_id: &str, invite: &[u8]) -> Result<()> {
        replace_file(&self.path(node, asset_id)?, invite)
    }

    /// It was delivered, or is not to be any more.
    pub fn forget(&self, node: &str, asset_id: &str) -> Result<()> {
        match std::fs::remove_file(self.path(node, asset_id)?) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(e).context("forget the invite")
            }
            _ => Ok(()),
        }
    }

    /// The assets that `node` is to be invited to.
    pub fn assets_for(&self, node: &str) -> Vec<String> {
        let Ok(node) = file_name(node) else {
            return Vec::new();
        };
        let files = std::fs::read_dir(self.dir.join(node));
        let names = files.into_iter().flatten().flatten();
        names
            .filter_map(|file| file.file_name().into_string().ok())
            .filter(|name| file_name(name).is_ok())
            .collect()
    }

    /// Deliver what waits to every node that is linked, for as long as this node runs.
    pub async fn run(self, network: Arc<NetworkManager>) {
        let mut not_before: HashMap<String, Instant> = HashMap::new();
        loop {
            tokio::time::sleep(LOOKS_EVERY).await;
            not_before.retain(|_, until| *until > Instant::now());
            for (peer, _) in network.linked_peers().await {
                if not_before.contains_key(&peer.node_id) {
                    continue;
                }
                if let Err(e) = self.deliver(&network, &peer.node_id).await {
                    tracing::info!("An invite for {} waits on: {e:#}", peer.node_id);
                    not_before.insert(peer.node_id, Instant::now() + TRIES_AGAIN_AFTER);
                }
            }
        }
    }

    async fn deliver(&self, network: &NetworkManager, node: &str) -> Result<()> {
        for asset_id in self.assets_for(node) {
            let invite = std::fs::read(self.path(node, &asset_id)?)?;
            network
                .deliver_to_peer(node, TAG_SHARE_INVITE, &invite)
                .await?;
            self.forget(node, &asset_id)?;
        }
        Ok(())
    }

    fn path(&self, node: &str, asset_id: &str) -> Result<PathBuf> {
        Ok(self.dir.join(file_name(node)?).join(file_name(asset_id)?))
    }
}

#[cfg(test)]
#[path = "tests/waiting.rs"]
mod tests;
