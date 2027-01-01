// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What a gateway tells a node that wants to join a network.

use serde::{Deserialize, Serialize};

/// The way into a network: `GET /api/v1/bootstrap` at a gateway.
///
/// The gateway's TLS certificate vouches for this answer, and the node it names
/// then has to prove its id in the STOQ handshake.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayEntry {
    /// The network the gateway belongs to.
    pub network_id: String,
    /// The node to connect to: BLAKE3 (hex) of its public signing key.
    pub node_id: String,
    /// Where it accepts STOQ connections, `host:port`.
    pub stoq_endpoint: String,
}

impl GatewayEntry {
    /// Where a gateway answers with it.
    pub const PATH: &'static str = "/api/v1/bootstrap";
}
