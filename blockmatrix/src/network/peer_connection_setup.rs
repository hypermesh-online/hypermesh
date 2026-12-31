use super::peer_metadata::PeerMetadata;
use super::*;

impl NetworkManager {
    pub(super) fn peer_endpoint(&self, addr: SocketAddr) -> Result<stoq::Endpoint> {
        // Always use the NetworkManager handshake path (flat JSON).
        // MatrixStoqIntegration::connect_to_node sends MatrixMessage::Announcement
        // which is incompatible with handle_incoming_handshake on the accept side.
        let ipv6 = match addr {
            SocketAddr::V6(v6) => *v6.ip(),
            SocketAddr::V4(v4) => v4.ip().to_ipv6_mapped(),
        };

        // WAN address validation: reject loopback when WAN mode is active
        let wan_enabled = self.transport.wan_enabled();
        if wan_enabled && !is_valid_wan_address(&ipv6) {
            return Err(anyhow!(
                "Cannot connect to loopback address {} in WAN mode",
                ipv6
            ));
        }

        // Warn about link-local addresses over WAN — they may not route
        if wan_enabled && (ipv6.segments()[0] & 0xffc0) == 0xfe80 {
            warn!(
                "Connecting to link-local address {} over WAN — may not route across subnets",
                ipv6
            );
        }
        let endpoint = stoq::Endpoint::new(ipv6, addr.port());

        Ok(endpoint)
    }

    /// Perform bilateral handshake via STOQ protocol layer.
    ///
    /// Opens a stream, writes a `CONN_TYPE_HANDSHAKE` discriminator byte,
    /// then delegates to `stoq::initiate_handshake_on_stream()` which
    /// implements the 3-message challenge-response protocol (R11) using
    /// NodeSigner and StateProofProvider traits.
    ///
    /// After the STOQ crypto handshake, exchanges a blockmatrix-level
    /// metadata message carrying `network_id` (for multi-node sync).
    ///
    /// Returns what the handshake proved, for [`PeerRegistry::admit`].
    pub(super) async fn exchange_node_info(
        &self,
        connection: &Arc<stoq::Connection>,
        our_network_id: &str,
        expected: Option<&str>,
    ) -> Result<PeerSession> {
        let coord = self.local_coordinate;
        let local_coord = (coord.x, coord.y, coord.z);

        // Open stream and write connection-type discriminator before handshake
        let mut stream = connection.open_stream().await?;
        stream.write_discriminator(CONN_TYPE_HANDSHAKE).await?;

        let result = stoq::initiate_handshake_on_stream(
            &mut stream,
            self.signer.as_ref(),
            self.proof_provider.as_ref(),
            local_coord,
        )
        .await?;

        // The peer admits this node once it has its metadata, so a node that was
        // not meant to be here is left before that.
        if let Some(expected) = expected.filter(|id| *id != result.peer_node_id) {
            connection.close();
            let addr = connection.endpoint().to_socket_addr();
            let found = &result.peer_node_id;
            return Err(anyhow!("the node at {addr} is {found}, not {expected}"));
        }

        // The dialling side speaks first.
        let ours = PeerMetadata {
            network_id: our_network_id.to_string(),
            encryption_key: self.encryption_key.clone(),
            lets_unread: connection.lets_unread(),
        };
        ours.send(&mut stream).await?;
        let theirs = PeerMetadata::read(&mut stream).await;
        connection.may_leave_unread(theirs.lets_unread);

        let _ = stream.finish_send();

        let coordinate = MatrixCoordinate::new(
            result.peer_coordinate.0,
            result.peer_coordinate.1,
            result.peer_coordinate.2,
        )
        .map_err(|e| anyhow!("Invalid peer coordinate: {e}"))?;

        let node_id = result.peer_node_id;
        Ok(PeerSession {
            node: NetworkNode {
                coordinate,
                address: connection.endpoint().to_socket_addr(),
                node_id: node_id.clone(),
                privacy_mode: PrivacyMode::PUBLIC, // Will be negotiated later
                connection: Some(connection.clone()),
                load: None,
            },
            kyber_pubkey: theirs
                .encryption_key
                .and_then(|key| key.verify(&node_id, &result.peer_pubkey)),
            pubkey: result.peer_pubkey,
            proof: result.peer_proof,
            // Ingress boundary: the peer's advertised wire string becomes its
            // canonical NetworkId here (and only here on this path).
            network_id: NetworkId::from_wire_str(&theirs.network_id),
            dialled: true,
            asked_for: false,
        })
    }
}
