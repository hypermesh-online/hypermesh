// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Real QUIC connections to a real STOQ transport.

use super::*;
use crate::transport::certificates::types::AcceptAllVerifier;
use crate::transport::{Endpoint, NetworkType, StoqTransport, TransportConfig};
use rustls::NamedGroup;
use std::net::{Ipv6Addr, SocketAddr};

async fn node() -> StoqTransport {
    let config = TransportConfig {
        bind_address: Ipv6Addr::LOCALHOST,
        port: 0,
        enable_kernel_acceleration: false,
        ..TransportConfig::default()
    };
    let node = StoqTransport::new_for_network(config, NetworkType::Anonymous).await;
    node.expect("test: transport")
}

/// Dial `node` with a client that offers what `provider` offers.
async fn dial(node: &StoqTransport, provider: CryptoProvider) -> bool {
    let mut tls = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(VERSIONS)
        .expect("test: versions")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAllVerifier))
        .with_no_client_auth();
    tls.alpn_protocols = vec![crate::protocol::STOQ_ALPN.to_vec()];
    let quic = quinn::crypto::rustls::QuicClientConfig::try_from(tls).expect("test: quic");
    let local = SocketAddr::from((Ipv6Addr::LOCALHOST, 0));
    let mut client = quinn::Endpoint::client(local).expect("test: client");
    client.set_default_client_config(quinn::ClientConfig::new(Arc::new(quic)));
    let address = node.local_addr().expect("test: address");
    let dialled = client.connect(address, "localhost").expect("test: dial");
    let (accepted, dialled) = tokio::join!(node.accept_next(), dialled);
    assert_eq!(accepted.is_ok(), dialled.is_ok());
    dialled.is_ok()
}

#[tokio::test]
async fn only_the_hybrid_exchange_connects() {
    let node = node().await;
    let everything = aws_lc_rs::default_provider();
    let (hybrid, mut classical) = (everything.clone(), everything.clone());
    classical
        .kx_groups
        .retain(|group| group.name() != NamedGroup::X25519MLKEM768);
    assert!(!classical.kx_groups.is_empty());
    assert!(!dial(&node, classical).await);
    #[allow(deprecated)] // A client that has never heard of the exchange.
    let old = rustls::crypto::ring::default_provider();
    assert!(!dial(&node, old).await);
    assert!(dial(&node, hybrid).await);
}

#[tokio::test]
async fn each_connection_has_its_own_binding_and_both_ends_agree_on_it() {
    let (server, client) = (node().await, node().await);
    let port = server.local_addr().expect("test: address").port();
    let endpoint = Endpoint::new(Ipv6Addr::LOCALHOST, port);
    let mut bindings = Vec::new();
    for _ in 0..2 {
        let (theirs, ours) = tokio::join!(server.accept(), client.connect(&endpoint));
        let (theirs, ours) = (theirs.expect("test: accept"), ours.expect("test: dial"));
        let mut stream = ours.open_stream().await.expect("test: open");
        stream.write_discriminator(1).await.expect("test: write");
        let accepted = theirs.accept_stream().await.expect("test: stream");
        let binding = stream.channel_binding().expect("test: binding");
        assert_eq!(binding, accepted.channel_binding().expect("test: binding"));
        bindings.push(binding);
    }
    assert_ne!(bindings[0], bindings[1]);
}
