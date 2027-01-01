// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use std::net::{Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use tokio::time::timeout;

use super::StoqTransport;
use crate::transport::certificate_strategy::NetworkType;
use crate::transport::config::TransportConfig;

async fn server() -> Result<StoqTransport> {
    server_for(TransportConfig::default()).await
}

async fn server_for(limits: TransportConfig) -> Result<StoqTransport> {
    let config = TransportConfig {
        bind_address: Ipv6Addr::LOCALHOST,
        port: 0,
        enable_kernel_acceleration: false,
        ..limits
    };
    StoqTransport::new_for_network(config, NetworkType::Anonymous).await
}

async fn client(server: &StoqTransport, bad_alpn: bool) -> Result<quinn::Endpoint> {
    let mut crypto = server.cert_manager.client_crypto_config().await?;
    if bad_alpn {
        crypto.alpn_protocols = vec![b"stoq-invalid-alpn".to_vec()];
    }
    let quic = quinn::crypto::rustls::QuicClientConfig::try_from(crypto)?;
    let config = quinn::ClientConfig::new(Arc::new(quic));
    let mut endpoint = quinn::Endpoint::client(SocketAddr::from((Ipv6Addr::LOCALHOST, 0)))?;
    endpoint.set_default_client_config(config);
    Ok(endpoint)
}

#[tokio::test]
async fn idle_is_pending_and_close_is_terminal_for_both_apis() -> Result<()> {
    let server = server().await?;
    assert!(timeout(Duration::from_millis(100), server.accept_next())
        .await
        .is_err());
    server.shutdown().await;
    let next = timeout(Duration::from_secs(5), server.accept_next()).await??;
    assert!(next.is_none());
    let error = timeout(Duration::from_secs(5), server.accept()).await?;
    assert_eq!(
        error.err().map(|e| e.to_string()).as_deref(),
        Some("No incoming connection")
    );
    Ok(())
}

#[tokio::test]
async fn bad_alpn_is_error_and_later_good_connection_is_accepted() -> Result<()> {
    let server = server().await?;
    let addr = server.local_addr()?;
    let bad = client(&server, true).await?;
    let bad_connect = bad.connect(addr, "localhost")?;
    let (accepted, client_result) = timeout(Duration::from_secs(5), async {
        tokio::join!(server.accept_next(), bad_connect)
    })
    .await?;
    assert!(accepted.is_err(), "bad ALPN must be a per-peer error");
    assert!(client_result.is_err(), "bad ALPN must fail on the client");
    let good = client(&server, false).await?;
    let good_connect = good.connect(addr, "localhost")?;
    let (accepted, client_result) = timeout(Duration::from_secs(5), async {
        tokio::join!(server.accept_next(), good_connect)
    })
    .await?;
    assert!(accepted?.is_some(), "later peer must still be accepted");
    let connection = client_result?;
    connection.close(0u32.into(), b"test complete");
    server.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn a_full_server_refuses_until_a_connection_closes() -> Result<()> {
    refuses_a_second_until_the_first_closes(TransportConfig {
        max_connections: Some(1),
        ..TransportConfig::default()
    })
    .await
}

#[tokio::test]
async fn a_home_with_its_share_is_refused_until_one_of_its_connections_closes() -> Result<()> {
    refuses_a_second_until_the_first_closes(TransportConfig {
        max_connections_per_home: 1,
        ..TransportConfig::default()
    })
    .await
}

async fn refuses_a_second_until_the_first_closes(limits: TransportConfig) -> Result<()> {
    let server = server_for(limits).await?;
    let addr = server.local_addr()?;
    let caller = client(&server, false).await?;
    let dial = || caller.connect(addr, "localhost");
    let (accepted, first) = tokio::join!(server.accept_next(), dial()?);
    let (accepted, first) = (accepted?.expect("test: first caller"), first?);

    let next = tokio::spawn({
        let server = server.clone();
        async move { server.accept_next().await }
    });
    let refused = timeout(Duration::from_secs(5), dial()?).await?;
    assert!(refused.is_err(), "the limit is one connection");
    assert_eq!(server.active_connections(), 1);

    first.close(0u32.into(), b"test complete");
    timeout(Duration::from_secs(5), accepted.inner.closed()).await?;
    let retried = timeout(Duration::from_secs(5), async {
        loop {
            match dial().expect("test: dial").await {
                Ok(connection) => break connection,
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        }
    })
    .await?;
    let second = next.await??.expect("test: second caller");
    assert_ne!(second.id(), accepted.id());
    assert_eq!(server.active_connections(), 1, "closed ones are not kept");
    retried.close(0u32.into(), b"test complete");
    server.shutdown().await;
    Ok(())
}
