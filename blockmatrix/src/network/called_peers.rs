// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The peers this node's user told it to connect to. It goes on calling them, also after a
//! restart, until the user disconnects.

use anyhow::Result;
use hypermesh_lib::PrivacyMode;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::Path;

use crate::persistence::kept::Kept;

/// A call counts in the network and the mode it was made in: who goes public does not call the
/// peers of a private network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Call {
    address: SocketAddr,
    /// Who answered there, or was asked for. No other node is accepted.
    node_id: Option<String>,
    network_id: String,
    mode: PrivacyMode,
}

#[derive(Debug, Clone)]
pub struct CalledPeers {
    calls: Kept<Vec<Call>>,
    network_id: String,
    mode: PrivacyMode,
}

impl Default for CalledPeers {
    fn default() -> Self {
        Self {
            calls: Kept::default(),
            network_id: String::new(),
            mode: PrivacyMode::PRIVATE,
        }
    }
}

impl CalledPeers {
    pub fn in_data_dir(data_dir: &Path, network_id: &str, mode: PrivacyMode) -> Result<Self> {
        Ok(Self {
            calls: Kept::in_file(data_dir.join("called_peers.json"))?,
            network_id: network_id.to_string(),
            mode,
        })
    }

    /// The addresses to call, and who is expected there.
    pub fn list(&self) -> Vec<(SocketAddr, Option<String>)> {
        self.calls.read(|calls| {
            let ours = calls.iter().filter(|call| self.counts(call));
            ours.map(|call| (call.address, call.node_id.clone()))
                .collect()
        })
    }

    /// Call `address`, and `node_id` nowhere else any more. Returns where else it was called. It
    /// counts at once; an error says that a restart will not know of it.
    pub(super) fn add(
        &self,
        address: SocketAddr,
        node_id: Option<&str>,
    ) -> Result<Vec<SocketAddr>> {
        let mut elsewhere = Vec::new();
        self.calls.insist(|calls| {
            let before = calls.clone();
            let mut call = Call {
                address,
                node_id: node_id.map(str::to_string),
                network_id: self.network_id.clone(),
                mode: self.mode,
            };
            calls.retain(|known| {
                if !self.counts(known) {
                    return true;
                }
                if known.address == address {
                    call.node_id = call.node_id.take().or_else(|| known.node_id.clone());
                    return false;
                }
                let moved = node_id.is_some() && known.node_id.as_deref() == node_id;
                if moved {
                    elsewhere.push(known.address);
                }
                !moved
            });
            calls.push(call);
            *calls != before
        })?;
        Ok(elsewhere)
    }

    /// Whether the user asked for whoever is at `address`, and nobody has answered so far.
    pub(super) fn waits_for_anybody(&self, address: SocketAddr) -> bool {
        self.list().contains(&(address, None))
    }

    /// The same goes for this.
    pub(super) fn remove(&self, gone: impl Fn(SocketAddr, Option<&str>) -> bool) -> Result<()> {
        self.calls.insist(|calls| {
            let before = calls.len();
            calls.retain(|call| !self.counts(call) || !gone(call.address, call.node_id.as_deref()));
            calls.len() != before
        })
    }

    fn counts(&self, call: &Call) -> bool {
        call.network_id == self.network_id && call.mode == self.mode
    }
}

#[cfg(test)]
#[path = "tests/called_peers.rs"]
mod tests;
