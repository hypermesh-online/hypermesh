// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Utility handlers — sync reply, metrics, gossip.

use tracing::debug;

use crate::network::stoq_integration::MatrixMessage;

use super::super::PeerContext;
use super::protocol::TAG_SYNC_MESSAGE;

/// Serialize and send a sync reply on the given stream.
pub(super) async fn send_sync_reply(stream: &mut stoq::Stream, reply_msg: &MatrixMessage) {
    let reply_data = match serde_json::to_vec(reply_msg) {
        Ok(d) => d,
        Err(e) => {
            debug!("Failed to serialize sync reply: {}", e);
            return;
        }
    };
    let mut tagged = Vec::with_capacity(1 + reply_data.len());
    tagged.push(TAG_SYNC_MESSAGE);
    tagged.extend_from_slice(&reply_data);
    if let Err(e) = stream.send(&tagged).await {
        debug!("Failed to send sync reply: {}", e);
    }
}

// ── Metrics handler ─────────────────────────────────────────────

/// Feed one received metrics frame into the ngauge ingestion pipeline.
pub(super) fn ingest_metrics(data: &[u8], peer_ctx: Option<&PeerContext>) {
    // Validate it's parseable JSON (MetricsFrame format)
    let frame_json = match serde_json::from_slice::<serde_json::Value>(data) {
        Ok(frame) => {
            let source = frame
                .get("source_node")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown");
            debug!(
                "Received metrics frame from {} ({} bytes)",
                hypermesh_lib::shorten(source, 8),
                data.len(),
            );
            Some(frame)
        }
        Err(e) => {
            debug!("Invalid metrics frame ({} bytes): {}", data.len(), e);
            None
        }
    };

    // Feed into ngauge ingestion pipeline when available (H2).
    #[cfg(feature = "intelligence")]
    if let (Some(ctx), Some(_json)) = (&peer_ctx, &frame_json) {
        if let Some(ref ingestion) = ctx.ngauge_ingestion {
            // Try to deserialize the JSON into an ngauge MetricsFrame.
            // MetricsReporter builds JSON manually, so this may fail for
            // older formats — log and continue rather than crashing.
            match serde_json::from_value::<ngauge::MetricsFrame>(_json.clone()) {
                Ok(metrics_frame) => match ingestion.lock() {
                    Ok(mut pipeline) => {
                        pipeline.ingest(metrics_frame);
                        debug!("Ingested metrics frame into ngauge pipeline");
                    }
                    Err(e) => {
                        debug!("Failed to lock ingestion pipeline: {e}");
                    }
                },
                Err(e) => {
                    debug!("Metrics frame not ngauge-compatible (ok for alpha): {e}");
                }
            }
        }
    }

    // Suppress unused warnings when intelligence feature is off.
    let _ = (&peer_ctx, &frame_json);
}

// ── Gossip handler ──────────────────────────────────────────────

/// Merge one received gossip message into the local gossip state.
pub(super) async fn ingest_gossip(data: &[u8], peer_ctx: Option<&PeerContext>) {
    let msg: super::super::gossip::GossipMessage = match serde_json::from_slice(data) {
        Ok(m) => m,
        Err(e) => {
            debug!("Invalid gossip message ({} bytes): {}", data.len(), e);
            return;
        }
    };

    let sender_short = hypermesh_lib::shorten(&msg.sender, 8).to_string();
    let entry_count = msg.entries.len();

    if let Some(ctx) = peer_ctx {
        if let Some(ref gossip) = ctx.gossip_protocol {
            let updated = gossip.process_incoming(msg).await;
            debug!(
                "Gossip from {}: {} entries, {} updated",
                sender_short, entry_count, updated,
            );
        } else {
            debug!(
                "Gossip from {} but no gossip protocol configured",
                sender_short
            );
        }
    } else {
        debug!("Gossip from {} but no PeerContext — dropping", sender_short);
    }
}
