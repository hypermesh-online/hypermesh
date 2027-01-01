// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Peer connection entry points: incoming-connection routing, handshake
//! flow, message-loop, and dispatch by wire tag.

use anyhow::{anyhow, Result};
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio::time::timeout;
use tracing::{debug, info, warn};

use crate::bootstrap::PrivacyMode;
use crate::matrix::coordinate::MatrixCoordinate;

use super::super::in_hand::{InHand, Turn, PATIENCE};
use super::super::passing_on::{FOR_ONE_PEER, SILENCE};
use super::super::peer_auth::{self, AuthenticatedPeers};
use super::super::{NetworkNode, PeerContext, CONN_TYPE_HANDSHAKE};

use super::asset_chain_handlers::handle_asset_chain;
use super::attestation_handlers::handle_mirror_attestation;
use super::distributed_ca::{
    handle_ca_key_share, handle_ca_sign_request, handle_ca_sign_response, handle_crl_request,
    handle_crl_response,
};
use super::message_utils::ingest_gossip;
use super::protocol::{
    largest_message, TAG_ASSET_CHAIN, TAG_CA_KEY_SHARE, TAG_CA_SIGN_REQUEST, TAG_CA_SIGN_RESPONSE,
    TAG_CERTIFICATE, TAG_CHAIN_QUESTION, TAG_CRL_REQUEST, TAG_CRL_RESPONSE, TAG_DIRECT_MESSAGE,
    TAG_GOSSIP, TAG_KEY_REQUEST, TAG_METRICS, TAG_MIRROR_ATTEST, TAG_PASSING_ON, TAG_PAYMENT,
    TAG_SHARD_ANNOUNCE, TAG_SHARD_FETCH, TAG_SHARD_LOCATE, TAG_SHARD_QUESTION, TAG_SHARD_SEND,
    TAG_SHARE_INVITE, TAG_SYNC_MESSAGE, TAG_TRANSFER, TAG_TRANSFER_LOCK, TAG_TRANSFER_REGISTER_ACK,
    TAG_TRANSFER_REGISTER_REQ, TAG_TRANSFER_RELEASE, TAG_TRANSFER_ROLLBACK,
};
use super::sync_and_reflection::{
    handle_direct_message, handle_shard_announce, handle_shard_dispatch, handle_shard_locate,
    handle_share_invite, handle_sync_message, handle_transfer_message, register_peer_as_reflector,
};
use super::transfer_handlers::{
    handle_transfer_lock, handle_transfer_register_ack, handle_transfer_register_req,
    handle_transfer_release, handle_transfer_rollback,
};

// ── Peer message loop ────────────────────────────────────────────────

/// Persistent read loop for a connected peer.
///
/// Accepts new streams from the connection, reads the full payload,
/// dispatches based on the first byte (tag), and handles the message.
/// Runs until the connection is closed.
pub(crate) async fn run_peer_message_loop(
    connection: Arc<stoq::Connection>,
    peer_node_id: String,
    peer_coord: MatrixCoordinate,
    ctx: Arc<PeerContext>,
) {
    let connection_id = connection.id();
    let short_id = hypermesh_lib::shorten(&peer_node_id, 8);
    info!(
        "Starting message loop for peer {} at ({},{},{})",
        short_id, peer_coord.x, peer_coord.y, peer_coord.z,
    );
    register_peer_as_reflector(&ctx, &peer_node_id, peer_coord).await;

    let shards = Arc::new(Semaphore::new(FOR_ONE_PEER));
    loop {
        let Some(mut stream) = accept_peer_stream(&connection, short_id).await else {
            break;
        };
        let heard = receive_peer_message(&mut stream, short_id, &ctx.incoming).await;
        let (data, _room) = match heard {
            Heard::Message(data, room) => (data, room),
            Heard::Nothing => continue,
            Heard::Stopped => {
                connection.close(); // Whatever else it has begun is in memory too.
                break;
            }
        };
        if matches!(data[0], TAG_PASSING_ON | TAG_SHARD_FETCH) {
            // This waits for other peers or for room, and must not hold up what else this one says.
            let turn = shards.clone().acquire_owned().await;
            let (peer, id, ctx) = (peer_node_id.clone(), connection_id.clone(), ctx.clone());
            let connection = connection.clone();
            tokio::spawn(async move {
                tokio::select! {
                    () = dispatch_message(&data, &mut stream, &peer, &id, &peer_coord, &ctx) => {}
                    // What was got for it makes room for others.
                    () = connection.falls_silent(SILENCE) => {}
                }
                drop(turn);
            });
            continue;
        }

        dispatch_message(
            &data,
            &mut stream,
            &peer_node_id,
            &connection_id,
            &peer_coord,
            &ctx,
        )
        .await;
    }

    cleanup_peer_registration(
        &peer_node_id,
        &connection_id,
        &CleanupContext::from(ctx.as_ref()),
    )
    .await;
}

async fn cleanup_peer_registration(
    peer_node_id: &str,
    connection_id: &str,
    ctx: &CleanupContext<'_>,
) {
    // Clean up peer from authenticated map
    peer_auth::remove_authenticated_peer(ctx.authenticated_peers, peer_node_id, connection_id)
        .await;

    crate::network::connected_peer_routes::remove_connection(
        ctx.connected_nodes,
        ctx.connected_routes,
        peer_node_id,
        connection_id,
    )
    .await;

    info!(
        "Cleaned up peer {} from auth and coord maps",
        hypermesh_lib::shorten(peer_node_id, 8),
    );
}

/// Mirror an authenticated peer into the kernel eBPF fast-path maps (P5).
///
/// Extracts the peer's IPv6 source address from the connection endpoint and
/// writes `pos_header_map[src].validated=1` + `policy_map[src].requires_pos=1`
/// via the shared orchestrator. This makes the kernel gate key on the SAME
/// source the userspace bilateral-PoS handshake authorized. IPv4-mapped
/// addresses are converted to their IPv6 form. No-op when no orchestrator is
/// present or no XDP program is attached (userspace-only tier unchanged).
fn mirror_peer_auth_to_kernel(ctx: &PeerContext, connection: &stoq::Connection) {
    let Some(ref ebpf) = ctx.ebpf else {
        return;
    };
    let addr = connection.endpoint().to_socket_addr();
    let ipv6 = match addr {
        std::net::SocketAddr::V6(v6) => *v6.ip(),
        std::net::SocketAddr::V4(v4) => v4.ip().to_ipv6_mapped(),
    };
    let src_ip = ipv6.octets();
    // HyperMesh peers sign with FALCON-1024 (algorithm indicator 0x01).
    if let Err(e) = ebpf.set_peer_pos_validated(src_ip, true, hypermesh_ebpf::ALG_FALCON_1024) {
        debug!("eBPF peer-auth mirror skipped: {e}");
    }
}

// ── Incoming connection handler ───────────────────────────────────────

/// What an accepted connection needs from the [`NetworkManager`](crate::network::NetworkManager).
pub(crate) struct LocalNode {
    pub nodes: crate::network::connected_peer_routes::NetworkNodes,
    pub routes: crate::network::connected_peer_routes::ConnectedPeerRoutes,
    pub authenticated: AuthenticatedPeers,
    pub dropped: crate::network::DroppedPeers,
    pub known_keys: crate::network::KnownKeys,
    pub coordinate: MatrixCoordinate,
    pub signer: Arc<dyn hypermesh_lib::NodeSigner>,
    pub proof_provider: Arc<dyn hypermesh_lib::StateProofProvider>,
    pub encryption_key: Option<crate::network::SignedEncryptionKey>,
}

/// Let a caller in once it has proven who it is. Messages, gossip and metrics
/// come over the link this makes; a caller that opens with one is refused.
pub(crate) async fn handle_incoming_connection(
    connection: Arc<stoq::Connection>,
    local: LocalNode,
    peer_ctx: Option<Arc<PeerContext>>,
) -> Result<()> {
    let mut stream = connection.accept_stream().await?;
    match stream.read_discriminator().await? {
        CONN_TYPE_HANDSHAKE => {
            handle_handshake_connection(connection, &mut stream, local, peer_ctx).await
        }
        other => Err(anyhow!(
            "a caller opened with 0x{other:02x} instead of a handshake"
        )),
    }
}

// ── Dispatch-routing unit tests ───────────────────────────────────────
//
// These drive the REAL `route_message` — the pure routing decision that
// `dispatch_message` executes — so the tag→handler wiring and the auth gate
// are proved BY STRUCTURE, without constructing a QUIC `stream`. The
// integration suites (`tests/s3_4_*`) prove the codec and the accept gate; this
// closes the remaining gap: that a framed `TAG_ASSET_CHAIN` / `TAG_MIRROR_ATTEST`
// from an authenticated peer actually routes to its handler, and that an
// unauthenticated one is dropped by the auth gate before the handler.
mod dispatch;
mod handshake;
mod routes;
#[cfg(test)]
mod tests;
pub(crate) use dispatch::dispatch_message;
use handshake::handle_handshake_connection;
pub use routes::message_requires_auth;
use routes::{route_message, Handler, Route};

async fn accept_peer_stream(connection: &stoq::Connection, short_id: &str) -> Option<stoq::Stream> {
    match connection.accept_stream().await {
        Ok(stream) => Some(stream),
        Err(e) => {
            debug!("Peer {} connection closed: {}", short_id, e);
            None
        }
    }
}

/// What came of listening to a peer.
enum Heard {
    /// A message, not empty, and the room it takes if it is large.
    Message(Vec<u8>, Option<Turn>),
    /// Nothing that can be used.
    Nothing,
    /// It stopped in the middle.
    Stopped,
}

/// A larger message has to wait for room.
const SMALL: usize = 64 * 1024;

/// Hear a message out. Nobody says how long one is, so it gets a place in the first `room`, and one in
/// the next if it turns out larger.
async fn receive_peer_message(stream: &mut stoq::Stream, short_id: &str, room: &[InHand]) -> Heard {
    let (mut message, mut turn, mut place) = (Vec::new(), None, SMALL);
    loop {
        let Ok(piece) = timeout(PATIENCE, stream.receive_piece()).await else {
            warn!("Closed the link to {short_id}: it stopped in the middle of a message");
            return Heard::Stopped;
        };
        match piece {
            Ok(Some(piece)) => message.extend_from_slice(&piece),
            Ok(None) if message.is_empty() => return Heard::Nothing,
            Ok(None) => return Heard::Message(message, turn),
            Err(e) => {
                warn!("Dropped a message from {short_id}: {e}");
                return Heard::Nothing;
            }
        }
        let most = message.first().map_or(0, |tag| largest_message(*tag));
        if message.len() > most {
            warn!("Dropped a message from {short_id}: {most} bytes are the most");
            return Heard::Nothing;
        }
        let larger = room.iter().find(|room| room.largest() > place);
        if let Some(room) = larger.filter(|_| message.len() > place) {
            turn = room.turn(stream.peer_address()).await.ok();
            place = room.largest();
            message.reserve_exact(place.min(most) - message.len());
        }
    }
}

struct CleanupContext<'a> {
    authenticated_peers: &'a AuthenticatedPeers,
    connected_routes: &'a crate::network::connected_peer_routes::ConnectedPeerRoutes,
    connected_nodes: &'a crate::network::connected_peer_routes::NetworkNodes,
}

impl<'a> From<&'a PeerContext> for CleanupContext<'a> {
    fn from(ctx: &'a PeerContext) -> Self {
        Self {
            authenticated_peers: &ctx.authenticated_peers,
            connected_routes: &ctx.connected_routes,
            connected_nodes: &ctx.connected_nodes,
        }
    }
}
mod fetch;
