// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What carries a transfer to the other side, and who may take part.

use async_trait::async_trait;
use std::time::Duration;

use crate::gateway::transfer_protocol::{
    PeerCertFingerprint, TransferLockMessage, TransferRegisterAck, TransferRegisterRequest,
    TransferRelease, TransferRollback,
};
use crate::gateway::GatewayError;

/// Abstract transport used by [`TransferCoordinator`] to ship wire
/// messages between source and target nodes. The real implementation
/// wraps STOQ; tests use an in-process mock that captures sent messages.
#[async_trait]
pub trait TransferTransport: Send + Sync {
    /// Broadcast a `TAG_TRANSFER_LOCK` payload to all connected peers.
    async fn broadcast_lock(&self, msg: TransferLockMessage) -> Result<(), GatewayError>;

    /// Send a `TAG_TRANSFER_REGISTER_REQ` to a specific peer and await
    /// the matching `TAG_TRANSFER_REGISTER_ACK`. Implementations are
    /// responsible for honouring `deadline`; the coordinator additionally
    /// guards with its own `tokio::time::timeout` so a misbehaving
    /// transport cannot stall the state machine.
    async fn send_register_request(
        &self,
        peer: &PeerCertFingerprint,
        req: TransferRegisterRequest,
        deadline: Duration,
    ) -> Result<TransferRegisterAck, GatewayError>;

    /// Broadcast a `TAG_TRANSFER_RELEASE` payload.
    async fn broadcast_release(&self, msg: TransferRelease) -> Result<(), GatewayError>;

    /// Broadcast a `TAG_TRANSFER_ROLLBACK` payload.
    async fn broadcast_rollback(&self, msg: TransferRollback) -> Result<(), GatewayError>;
}

/// Federation gate consulted by `initiate` before any wire traffic. Wraps
/// [`trustchain::ca::FederationManager::is_federation_signed`] so that
/// blockmatrix does not need to depend on FederationManager directly when
/// running in alpha-default inert mode.
#[async_trait]
pub trait FederationGate: Send + Sync {
    /// Returns `true` iff the peer's certificate is federation-signed and
    /// the peer is not currently in `Untrusted` state.
    async fn allow_peer(&self, peer: &PeerCertFingerprint) -> bool;
}

/// Always-allow gate — used by tests and by Phase G.1 when no federation
/// manager is wired (alpha-default inert).
pub struct AllowAllFederation;

#[async_trait]
impl FederationGate for AllowAllFederation {
    async fn allow_peer(&self, _peer: &PeerCertFingerprint) -> bool {
        true
    }
}

/// Always-deny gate — used by tests to assert that unfederated peers are
/// rejected before any wire traffic.
pub struct DenyAllFederation;

#[async_trait]
impl FederationGate for DenyAllFederation {
    async fn allow_peer(&self, _peer: &PeerCertFingerprint) -> bool {
        false
    }
}
