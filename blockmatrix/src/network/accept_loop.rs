// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Terminal-aware incoming connection loop.

use anyhow::Result;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;
use tracing::{info, warn};

use super::{message_handlers, NetworkManager, PeerContext};

/// How long a caller may take to prove who it is, as long as a dialling node waits.
const PROOF_TIMEOUT: Duration = Duration::from_secs(10);

impl NetworkManager {
    /// Accept peers until the STOQ endpoint closes or its driver is lost.
    /// Peer handshake failures remain per-connection errors, not a shutdown signal.
    pub async fn accept_connections(&self, peer_ctx: Option<Arc<PeerContext>>) -> Result<()> {
        info!("Starting to accept incoming connections");
        while self.accept_one(&peer_ctx).await {}
        Ok(())
    }

    async fn accept_one(&self, peer_ctx: &Option<Arc<PeerContext>>) -> bool {
        match self.transport.accept_next().await {
            Ok(Some(connection)) => self.dispatch_accepted(connection, peer_ctx).await,
            Ok(None) => {
                info!("STOQ endpoint closed; incoming accept loop stopped");
                false
            }
            Err(e) => {
                warn!("Failed to accept connection: {}", e);
                true
            }
        }
    }

    async fn dispatch_accepted(
        &self,
        connection: Arc<stoq::Connection>,
        peer_ctx: &Option<Arc<PeerContext>>,
    ) -> bool {
        if self.nodes.read().await.len() >= 50 {
            warn!("Max peers (50) reached, rejecting connection");
            connection.close();
            return true;
        }
        self.spawn_incoming_handler(connection, peer_ctx.clone());
        true
    }

    fn spawn_incoming_handler(
        &self,
        connection: Arc<stoq::Connection>,
        peer_ctx: Option<Arc<PeerContext>>,
    ) {
        let local = message_handlers::LocalNode {
            nodes: self.nodes.clone(),
            routes: self.connected_routes.clone(),
            authenticated: self.authenticated_peers.clone(),
            dropped: self.dropped.clone(),
            coordinate: self.local_coordinate,
            signer: self.signer.clone(),
            proof_provider: self.proof_provider.clone(),
            cert_manager: self.transport.cert_manager.clone(),
            encryption_key: self.encryption_key.clone(),
        };
        tokio::spawn(async move {
            let caller = connection.clone();
            let proving = message_handlers::handle_incoming_connection(caller, local, peer_ctx);
            let failure = match timeout(PROOF_TIMEOUT, proving).await {
                Ok(Ok(())) => return,
                Ok(Err(e)) => e.to_string(),
                Err(_) => "the caller did not prove who it is in time".to_string(),
            };
            warn!("Incoming connection handling failed: {failure}");
            connection.close();
        });
    }
}
