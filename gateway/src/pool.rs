// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The connection to a service behind the gateway. One carries every request at a time.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use bytes::Bytes;
use h3::client::SendRequest;
use quinn::{ClientConfig, Endpoint};
use tokio::sync::Mutex;
use tracing::info;

use crate::config::ConnectionPoolConfig;

/// Alpha: accept any TLS cert from localhost backend services.
#[derive(Debug)]
struct AlphaAcceptAllVerifier;

impl rustls::client::danger::ServerCertVerifier for AlphaAcceptAllVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        rustls::crypto::aws_lc_rs::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// An open connection to the service.
#[derive(Clone)]
pub struct Open {
    quic: quinn::Connection,
    pub requests: SendRequest<h3_quinn::OpenStreams, Bytes>,
}

impl Open {
    /// Messages received so far. A service that is there confirms every request, however long it
    /// takes to answer it.
    pub fn heard(&self) -> u64 {
        self.quic.stats().udp_rx.datagrams
    }

    /// The service is gone; the next request connects again.
    pub fn give_up(&self) {
        self.quic.close(quinn::VarInt::from_u32(0), b"no answer");
    }
}

/// Connects to one service when it is needed, and again when it has gone away.
#[derive(Clone)]
pub struct ConnectionPool {
    endpoint: Endpoint,
    backend_addr: SocketAddr,
    server_name: String,
    connect_timeout: Duration,
    open: Arc<Mutex<Option<Open>>>,
}

impl ConnectionPool {
    /// `server_name` is the name asked for in the TLS handshake.
    pub fn new(
        backend_addr: SocketAddr,
        server_name: impl Into<String>,
        config: &ConnectionPoolConfig,
    ) -> Result<Self> {
        // Alpha: Accept self-signed certs from local backend services.
        // TODO: Pin TrustChain CA root cert for production.
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut tls_config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AlphaAcceptAllVerifier))
            .with_no_client_auth();
        tls_config.alpn_protocols = vec![b"h3".to_vec()];

        let mut client_config = ClientConfig::new(Arc::new(
            quinn::crypto::rustls::QuicClientConfig::try_from(tls_config)?,
        ));
        let mut transport = quinn::TransportConfig::default();
        transport.keep_alive_interval(Some(config.keep_alive_interval));
        transport.max_idle_timeout(Some(config.idle_timeout.try_into()?));
        client_config.transport_config(Arc::new(transport));

        let mut endpoint = Endpoint::client("[::]:0".parse()?)?;
        endpoint.set_default_client_config(client_config);
        Ok(Self {
            endpoint,
            backend_addr,
            server_name: server_name.into(),
            connect_timeout: config.connect_timeout,
            open: Arc::default(),
        })
    }

    /// The connection, made anew if it was never made or has ended.
    pub async fn get_connection(&self) -> Result<Open> {
        // The time spent waiting for somebody else's attempt counts, too.
        tokio::time::timeout(self.connect_timeout, async {
            let mut current = self.open.lock().await;
            if let Some(open) = &*current {
                if open.quic.close_reason().is_none() {
                    return Ok(open.clone());
                }
            }
            let open = self.connect().await?;
            info!("Connected to {} at {}", self.server_name, self.backend_addr);
            *current = Some(open.clone());
            Ok(open)
        })
        .await
        .with_context(|| format!("{} does not answer", self.backend_addr))?
    }

    async fn connect(&self) -> Result<Open> {
        let connecting = self
            .endpoint
            .connect(self.backend_addr, &self.server_name)?;
        let quic = connecting.await?;
        let (mut driver, requests) =
            h3::client::new(h3_quinn::Connection::new(quic.clone())).await?;
        tokio::spawn(async move { std::future::poll_fn(|cx| driver.poll_close(cx)).await });
        Ok(Open { quic, requests })
    }

    /// How long the service takes to greet a new caller. Nothing remembered is believed.
    pub async fn probe(&self) -> Result<Duration> {
        let start = Instant::now();
        let connecting = self
            .endpoint
            .connect(self.backend_addr, &self.server_name)?;
        let quic = connecting.await?;
        quic.close(quinn::VarInt::from_u32(0), b"");
        Ok(start.elapsed())
    }
}
