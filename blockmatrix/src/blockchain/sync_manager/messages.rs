// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Sync messages, answered and asked.

use hypermesh_lib::NetworkId;
use tracing::{debug, warn};

use super::{BlockProvider, SyncManager, SyncState};
use crate::blockchain::sync_protocol::SyncMessage;

impl SyncManager {
    /// Process an incoming sync message and return an optional response.
    ///
    /// When a `BlockProvider` is supplied, `SyncRequest` responses are
    /// populated with real block hashes from the local chain.  Without a
    /// provider the response contains an empty hash list (legacy behaviour).
    pub fn process_sync_message(&mut self, msg: SyncMessage) -> Option<SyncMessage> {
        self.process_sync_message_with_provider(msg, None)
    }

    /// Process a sync message using the given block provider for data lookup.
    pub fn process_sync_message_with_provider(
        &mut self,
        msg: SyncMessage,
        provider: Option<&dyn BlockProvider>,
    ) -> Option<SyncMessage> {
        match msg {
            SyncMessage::Request {
                network_id,
                from_height,
                max_blocks,
            } => self.handle_sync_request(&network_id, from_height, max_blocks, provider),

            SyncMessage::Announce {
                network_id,
                block_height,
                block_hash,
            } => self.handle_sync_announce(&network_id, block_height, &block_hash),

            SyncMessage::Response {
                network_id,
                block_hashes,
                peer_height,
            } => self.handle_sync_response(&network_id, block_hashes, peer_height),

            // Genesis/Header/Block request-response variants are handled
            // at the dispatch layer (SyncDispatcher), not SyncManager.
            SyncMessage::GenesisRequest { .. }
            | SyncMessage::GenesisResponse { .. }
            | SyncMessage::HeaderRequest { .. }
            | SyncMessage::HeaderResponse { .. }
            | SyncMessage::BlockRequest { .. }
            | SyncMessage::BlockResponse { .. } => {
                debug!("SyncManager: genesis/header/block messages handled by dispatcher");
                None
            }
        }
    }

    /// Handle a SyncRequest: return block hashes from the provider or empty.
    pub(super) fn handle_sync_request(
        &self,
        network_id: &str,
        from_height: u64,
        max_blocks: u32,
        provider: Option<&dyn BlockProvider>,
    ) -> Option<SyncMessage> {
        if !self.is_member(network_id) {
            warn!(
                network = %network_id,
                "Received sync request for unknown network"
            );
            return None;
        }

        debug!(
            network = %network_id,
            from = from_height,
            max = max_blocks,
            "Processing sync request"
        );

        let (block_hashes, peer_height) = match provider {
            Some(bp) => bp.get_block_hashes(from_height, max_blocks),
            None => (Vec::new(), from_height),
        };

        Some(SyncMessage::Response {
            network_id: network_id.to_string(),
            block_hashes,
            peer_height,
        })
    }

    /// Handle a SyncAnnounce: trigger resync if we are too far behind.
    pub(super) fn handle_sync_announce(
        &mut self,
        network_id: &str,
        block_height: u64,
        block_hash: &str,
    ) -> Option<SyncMessage> {
        if !self.is_member(network_id) {
            return None;
        }

        debug!(
            network = %network_id,
            height = block_height,
            hash = %block_hash,
            "Received block announcement"
        );

        let key = NetworkId::from_wire_str(network_id);
        if let Some(SyncState::Synchronized { last_block_height }) = self.sync_states.get(&key) {
            if block_height > last_block_height + self.config.max_block_lag {
                self.sync_states.insert(
                    key,
                    SyncState::Syncing {
                        progress: 0.0,
                        peer_count: 1,
                    },
                );
            }
        }

        None
    }

    /// Handle a SyncResponse: update sync progress and notify observer.
    pub(super) fn handle_sync_response(
        &mut self,
        network_id: &str,
        block_hashes: Vec<String>,
        peer_height: u64,
    ) -> Option<SyncMessage> {
        if !self.is_member(network_id) {
            return None;
        }

        debug!(
            network = %network_id,
            blocks = block_hashes.len(),
            peer_height = peer_height,
            "Received sync response"
        );

        if block_hashes.is_empty() {
            self.sync_states.insert(
                NetworkId::from_wire_str(network_id),
                SyncState::Synchronized {
                    last_block_height: peer_height,
                },
            );
            self.notify_sync_complete(network_id, peer_height);
        }

        None
    }

    /// Notify the registered observer (if any) of a sync completion.
    pub(super) fn notify_sync_complete(&self, network_id: &str, block_height: u64) {
        if let Some(ref obs) = self.observer {
            obs.on_sync_complete(network_id, block_height);
        }
    }

    /// Generate a sync request for a specific network
    ///
    /// Returns None if the node is not a member or already synchronized.
    ///
    /// Phase I.1: when `prefer_headers_mode` is `true`, returns
    /// [`SyncMessage::HeaderRequest`] (lightweight — peer responds
    /// with `BlockHeader` structs instead of full blocks). This is
    /// the activation path for `HeaderRequest`/`HeaderResponse` (the
    /// types existed since Phase I substrate but were never produced).
    pub fn generate_sync_request(
        &self,
        network_id: &str,
        local_height: u64,
    ) -> Option<SyncMessage> {
        if !self.is_member(network_id) {
            return None;
        }

        let state = self
            .sync_states
            .get(&NetworkId::from_wire_str(network_id))?;

        match state {
            SyncState::Discovering | SyncState::Syncing { .. } => {
                if self.prefer_headers_mode {
                    Some(SyncMessage::HeaderRequest {
                        network_id: network_id.to_string(),
                        from_height: local_height,
                        max_count: 50,
                    })
                } else {
                    Some(SyncMessage::Request {
                        network_id: network_id.to_string(),
                        from_height: local_height,
                        max_blocks: 50,
                    })
                }
            }
            _ => None,
        }
    }

    /// Phase I.1: variant of [`generate_sync_request`] that takes a
    /// `&mut self` so it can increment the
    /// [`headers_only_sync_count`](Self::headers_only_sync_count)
    /// metric. Functionally equivalent otherwise.
    pub fn generate_sync_request_metered(
        &mut self,
        network_id: &str,
        local_height: u64,
    ) -> Option<SyncMessage> {
        let req = self.generate_sync_request(network_id, local_height);
        if let Some(SyncMessage::HeaderRequest { .. }) = req {
            self.headers_only_sync_count = self.headers_only_sync_count.saturating_add(1);
        }
        req
    }

    /// Get networks that need syncing (Discovering or Syncing state).
    ///
    /// Returns each network's wire label (not its `NetworkId`) so callers echo
    /// byte-identical `network_id` strings onto the wire when they build sync
    /// requests for these networks.
    pub fn networks_needing_sync(&self) -> Vec<&str> {
        self.network_memberships
            .iter()
            .filter(|(key, _)| {
                matches!(
                    self.sync_states.get(*key),
                    Some(SyncState::Discovering) | Some(SyncState::Syncing { .. })
                )
            })
            .map(|(_, membership)| membership.network_label.as_str())
            .collect()
    }
}
