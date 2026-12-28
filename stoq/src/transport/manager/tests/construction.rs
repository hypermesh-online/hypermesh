// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

#[test]
fn a_node_on_every_address_does_not_answer_ipv4() {
    let config = TransportConfig {
        bind_address: std::net::Ipv6Addr::UNSPECIFIED,
        ..TransportConfig::default()
    };
    let socket = bind_socket(&config).expect("test: bind");
    let socket = socket2::Socket::from(socket);
    assert!(socket.only_v6().expect("test: read option"));
}
