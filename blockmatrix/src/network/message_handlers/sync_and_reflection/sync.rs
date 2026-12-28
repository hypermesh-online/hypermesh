use super::*;

pub(in crate::network::message_handlers) async fn handle_sync_message(
    payload: &[u8],
    stream: &mut stoq::Stream,
    sender_node_id: &str,
    sender_coord: &MatrixCoordinate,
    ctx: &PeerContext,
) {
    let msg: MatrixMessage = match serde_json::from_slice(payload) {
        Ok(m) => m,
        Err(e) => {
            warn!(
                "Invalid sync message JSON from {}: {}",
                &sender_node_id[..8.min(sender_node_id.len())],
                e,
            );
            return;
        }
    };

    let sender_pos = hypermesh_lib::MatrixPosition {
        x: sender_coord.x as f64,
        y: sender_coord.y as f64,
        z: sender_coord.z as f64,
    };

    let (mut sm, mut rp) = tokio::join!(ctx.sync_manager.lock(), ctx.reflector_pool.lock(),);

    let mut dispatcher = sync_dispatch::SyncDispatcher {
        sync_manager: &mut sm,
        reflector_pool: &mut rp,
        // Our blocks hold records that concern nobody else.
        block_provider: None,
    };

    let response = dispatcher.dispatch(msg, sender_node_id, sender_pos);

    if let sync_dispatch::DispatchResponse::Reply(reply_msg) = response {
        send_sync_reply(stream, &reply_msg).await;
    }
}

pub(in crate::network::message_handlers) async fn register_peer_as_reflector(
    ctx: &PeerContext,
    peer_node_id: &str,
    peer_coord: MatrixCoordinate,
) {
    let network_id = ctx.network_id.clone();
    if network_id.is_empty() {
        return;
    }

    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let reflector = crate::network::reflector_pool::Reflector {
        node_id: peer_node_id.to_string(),
        position: hypermesh_lib::MatrixPosition {
            x: peer_coord.x as f64,
            y: peer_coord.y as f64,
            z: peer_coord.z as f64,
        },
        last_seen: now_secs,
        block_height: 0,
        health_score: 1.0,
        privacy_mode: crate::bootstrap::PrivacyMode::PUBLIC,
    };

    ctx.reflector_pool
        .lock()
        .await
        .register_reflector(&network_id, reflector);

    info!(
        "Registered accepted peer {} as reflector for {}",
        &peer_node_id[..8.min(peer_node_id.len())],
        &network_id,
    );
}
