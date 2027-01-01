// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What passed over a connection.

use super::Connection;

/// Counted by QUIC since the connection began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Traffic {
    /// Bytes sent in datagrams, with all that QUIC adds and sends again.
    pub sent_bytes: u64,
    pub received_bytes: u64,
    /// Packets sent that did not arrive.
    pub lost_packets: u64,
}

impl Connection {
    pub fn traffic(&self) -> Traffic {
        let stats = self.inner.stats();
        Traffic {
            sent_bytes: stats.udp_tx.bytes,
            received_bytes: stats.udp_rx.bytes,
            lost_packets: stats.path.lost_packets,
        }
    }
}
