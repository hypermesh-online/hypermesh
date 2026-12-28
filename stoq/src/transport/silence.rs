// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Tells a peer that is gone from one that is slow.

use std::time::Duration;
use tokio::time::{sleep, Instant};

use super::Connection;

/// How often to look.
const TICK: Duration = Duration::from_millis(250);
/// Datagrams that a peer need not answer: acknowledgements of its own, and one lost.
const UNANSWERED: u64 = 2;

impl Connection {
    /// Returns once the peer has answered nothing for `limit`, although data was sent to it.
    ///
    /// QUIC acknowledges what arrives, so a peer on a slow link, or one that is busy with what it
    /// got, is not silent. One that crashed or lost its network is, long before the connection
    /// counts as idle.
    pub async fn falls_silent(&self, limit: Duration) {
        let count = || {
            let stats = self.inner.stats();
            (stats.udp_rx.datagrams, stats.udp_tx.datagrams)
        };
        let (mut heard, mut sent) = count();
        let mut since = Instant::now();
        loop {
            sleep(TICK).await;
            let (heard_now, sent_now) = count();
            if heard_now != heard {
                (heard, sent, since) = (heard_now, sent_now, Instant::now());
            } else if since.elapsed() >= limit && sent_now > sent + UNANSWERED {
                return;
            }
        }
    }
}
