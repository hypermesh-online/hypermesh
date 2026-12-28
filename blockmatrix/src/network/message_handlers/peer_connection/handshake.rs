use super::*;
use crate::network::peer_admission::{Admission, Dropped, PeerRegistry, PeerSession};
use crate::network::peer_metadata::PeerMetadata;

/// Run bilateral PoS handshake, register the peer, optionally spawn message loop.
pub(super) async fn handle_handshake_connection(
    connection: Arc<stoq::Connection>,
    stream: &mut stoq::Stream,
    local: LocalNode,
    peer_ctx: Option<Arc<PeerContext>>,
) -> Result<()> {
    debug!("Accepted incoming connection — handshake discriminator");
    let at = local.coordinate;
    let result = stoq::accept_handshake(
        stream,
        local.signer.as_ref(),
        local.proof_provider.as_ref(),
        (at.x, at.y, at.z),
    )
    .await?;
    // Closed before the exchange is over, the dialler sees that it failed.
    if local.dropped.contains(&result.peer_node_id) {
        connection.close();
        return Err(Dropped(result.peer_node_id).into());
    }

    // The dialling side speaks first.
    let theirs = PeerMetadata::read(stream).await;
    let ours = PeerMetadata {
        network_id: peer_ctx
            .as_ref()
            .map(|c| c.network_id.clone())
            .unwrap_or_default(),
        encryption_key: local.encryption_key.clone(),
    };
    if let Err(e) = ours.send(stream).await {
        debug!("Failed to send handshake metadata to peer: {e}");
    }

    let coordinate = MatrixCoordinate::new(
        result.peer_coordinate.0,
        result.peer_coordinate.1,
        result.peer_coordinate.2,
    )
    .map_err(|e| anyhow!("Invalid peer coordinate: {e}"))?;
    let peer_node_id = result.peer_node_id.clone();
    let session = PeerSession {
        node: NetworkNode {
            coordinate,
            address: connection.endpoint().to_socket_addr(),
            node_id: peer_node_id.clone(),
            privacy_mode: PrivacyMode::PUBLIC,
            connection: Some(connection.clone()),
        },
        pubkey: result.peer_pubkey.clone(),
        proof: result.peer_proof.clone(),
        // The network the peer advertised, never our own.
        network_id: hypermesh_lib::NetworkId::from_wire_str(&theirs.network_id),
        dialled: false,
        asked_for: false,
        kyber_pubkey: theirs
            .encryption_key
            .and_then(|key| key.verify(&peer_node_id, &result.peer_pubkey)),
    };
    let registry = PeerRegistry {
        nodes: &local.nodes,
        routes: &local.routes,
        authenticated: &local.authenticated,
        dropped: &local.dropped,
    };
    let admission = registry.admit(local.signer.node_id(), &connection, session);
    if admission.await? == Admission::AlreadyLinked {
        return Ok(());
    }

    finish_accepted_peer(
        connection,
        peer_node_id,
        coordinate,
        peer_ctx,
        local,
        &result,
    )
    .await;

    Ok(())
}

/// Spawn CA enrollment on the acceptor side after a successful handshake.
fn spawn_acceptor_ca_enrollment(
    cert_manager: Arc<stoq::transport::certificates::CertificateManager>,
    node_id: String,
) {
    tokio::spawn(async move {
        enroll_acceptor_ca(cert_manager, node_id).await;
    });
}

async fn finish_accepted_peer(
    connection: Arc<stoq::Connection>,
    peer_node_id: String,
    coordinate: MatrixCoordinate,
    peer_ctx: Option<Arc<PeerContext>>,
    local: LocalNode,
    result: &stoq::protocol::bilateral::HandshakeResult,
) {
    info!(
        "Bilateral verification complete — added authenticated node {} (proof={} bytes, pubkey={} bytes)",
        &peer_node_id[..8.min(peer_node_id.len())],
        result.peer_proof.len(),
        result.peer_pubkey.len(),
    );

    // P5 unification: mirror this authenticated peer into the kernel
    // fast-path maps, keyed on the SAME IPv6 source P1 just authorized.
    // Writes pos_header_map[src].validated=1 + policy_map[src].requires_pos=1
    // so the XDP gate admits this source's HyperMesh traffic. No-op unless
    // an XDP program is attached (graceful degradation).
    if let Some(ref ctx) = peer_ctx {
        mirror_peer_auth_to_kernel(ctx, &connection);
    }

    // Request CA certificate in background (Phase 2 bootstrap)
    spawn_acceptor_ca_enrollment(local.cert_manager, local.signer.node_id().to_string());

    if let Some(ctx) = peer_ctx {
        tokio::spawn(async move {
            run_peer_message_loop(connection, peer_node_id, coordinate, ctx).await;
        });
    }
}

async fn enroll_acceptor_ca(
    cert_manager: Arc<stoq::transport::certificates::CertificateManager>,
    node_id: String,
) {
    let state_proof = match crate::network::ca_enrollment::generate_node_state_proof(&node_id).await
    {
        Ok(sp) => sp,
        Err(e) => {
            warn!("CA enrollment (acceptor): state proof generation failed: {e}");
            return;
        }
    };
    crate::network::ca_enrollment::spawn_ca_enrollment(cert_manager, node_id, state_proof);
}
