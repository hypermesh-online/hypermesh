// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! How busy the node beside this gateway is, as a stream of server-sent events.
//!
//! `GET /api/v1/ngauge/stream`, or `/api/v1/blockmatrix/ngauge/stream`. Each event is a
//! [`MetricsFrame`] in JSON. The node decides what it tells (`ngauge.public`): a public node its own
//! load, blurred by NGauge's privacy filter, every other node nothing, and then the answer is 503.
//!
//! However many are watching, the node is asked once in [`EVERY`]. The stream ends when the node
//! says nothing any more; a browser then connects again by itself.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::{header, Response, StatusCode};
use ngauge::streaming::{MetricsFrame, SseFrameBridge};
use tokio::sync::{mpsc, Mutex};

use crate::entry::NetworkEntry;

const PATHS: [&str; 2] = ["/api/v1/blockmatrix/ngauge/stream", "/api/v1/ngauge/stream"];
/// How often the node is asked.
const EVERY: Duration = Duration::from_secs(5);
/// How often something is sent, so that a caller who is gone is noticed.
const ALIVE: Duration = Duration::from_secs(15);

/// Returns true if `path` targets the ngauge SSE endpoint.
pub fn is_sse_path(path: &str) -> bool {
    PATHS.contains(&path)
}

/// The head of the answer, and its body bit by bit until there is no more.
pub struct SseResponse {
    pub parts: http::response::Parts,
    pub chunks: mpsc::Receiver<Bytes>,
}

/// What the node said last, for everybody who is watching.
pub struct NGaugeStream {
    node: Arc<NetworkEntry>,
    said: Mutex<Option<(Instant, Option<MetricsFrame>)>>,
}

impl NGaugeStream {
    pub fn new(node: Arc<NetworkEntry>) -> Arc<Self> {
        let said = Mutex::default();
        Arc::new(Self { node, said })
    }

    async fn latest(&self) -> Option<MetricsFrame> {
        let mut said = self.said.lock().await;
        match &*said {
            Some((at, frame)) if at.elapsed() < EVERY => frame.clone(),
            _ => {
                let frame = self.node.load().await;
                *said = Some((Instant::now(), frame.clone()));
                frame
            }
        }
    }

    /// Begin a stream; `None` if the node tells nothing. `held` is let go of when the stream ends.
    pub async fn open(self: &Arc<Self>, held: impl Send + 'static) -> Option<SseResponse> {
        let first = self.latest().await?;
        let (chunks, taken) = mpsc::channel(4);
        let stream = self.clone();
        tokio::spawn(async move {
            stream.pass_on(first, chunks).await;
            drop(held);
        });
        let head = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/event-stream")
            .header(header::CACHE_CONTROL, "no-store")
            .body(())
            .ok()?;
        Some(SseResponse {
            parts: head.into_parts().0,
            chunks: taken,
        })
    }

    async fn pass_on(&self, mut frame: MetricsFrame, chunks: mpsc::Sender<Bytes>) {
        let mut event = SseFrameBridge::encode_sse(&frame);
        let mut sent = Instant::now();
        loop {
            if let Some(event) = event.take() {
                if chunks.send(event.into()).await.is_err() {
                    return;
                }
                sent = Instant::now();
            }
            tokio::select! {
                () = tokio::time::sleep(EVERY) => {}
                () = chunks.closed() => return,
            }
            let Some(next) = self.latest().await else {
                return;
            };
            if next.timestamp_us != frame.timestamp_us {
                event = SseFrameBridge::encode_sse(&next);
                frame = next;
            } else if sent.elapsed() >= ALIVE {
                event = Some(SseFrameBridge::encode_keepalive());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_paths_are_known_and_no_other() {
        assert!(is_sse_path("/api/v1/blockmatrix/ngauge/stream"));
        assert!(is_sse_path("/api/v1/ngauge/stream"));
        for other in ["/api/v1/ngauge", "/api/v1/ngauge/stream/x", "/"] {
            assert!(!is_sse_path(other), "{other}");
        }
    }

    #[tokio::test]
    async fn without_a_node_there_is_no_stream() {
        let nowhere = tempfile::tempdir().expect("test: folder");
        let socket = nowhere.path().join("ctl.sock");
        let node = Arc::new(NetworkEntry::new(Some(socket), None));
        assert!(NGaugeStream::new(node).open(()).await.is_none());
    }
}
