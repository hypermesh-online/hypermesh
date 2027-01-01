// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Callers a gateway should not wait for, for the gate's `limits` scenario.
//!
//! usage: crowd <own-address> <gateway> <connections> <silent|slow>
//!
//! Opens the connections from one address and holds them. `silent` says nothing on them; `slow`
//! begins a request on each and never finishes its body. Prints one line of JSON when all are
//! open or refused, and one when the gateway has closed the last of them.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result};
use bytes::Bytes;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};

/// The certificate is not what this is about.
#[derive(Debug)]
struct AnyCertificate(rustls::crypto::CryptoProvider);

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn caller(own: IpAddr) -> Result<quinn::Endpoint> {
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let mut tls = rustls::ClientConfig::builder_with_provider(Arc::new(provider.clone()))
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
        .with_no_client_auth();
    tls.alpn_protocols = vec![b"h3".to_vec()];
    let tls = quinn::crypto::rustls::QuicClientConfig::try_from(tls)?;
    let mut config = quinn::ClientConfig::new(Arc::new(tls));
    // Without this the connections would end by themselves.
    let mut transport = quinn::TransportConfig::default();
    transport.keep_alive_interval(Some(std::time::Duration::from_secs(2)));
    config.transport_config(Arc::new(transport));
    let mut endpoint = quinn::Endpoint::client(SocketAddr::new(own, 0))?;
    endpoint.set_default_client_config(config);
    Ok(endpoint)
}

/// Begin a request and leave its body unfinished. Returns the answer's status.
async fn slow_request(connection: quinn::Connection) -> Result<u16> {
    let (mut driver, mut requests) = h3::client::new(h3_quinn::Connection::new(connection)).await?;
    tokio::spawn(async move { std::future::poll_fn(|cx| driver.poll_close(cx)).await });
    let request = http::Request::post("https://gateway/api/v1/trustchain/dns/resolve").body(())?;
    let mut stream = requests.send_request(request).await?;
    stream
        .send_data(Bytes::from_static(b"{\"domain\": "))
        .await?;
    Ok(stream.recv_response().await?.status().as_u16())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [own, gateway, connections, how] = args.as_slice() else {
        anyhow::bail!("usage: crowd <own-address> <gateway> <connections> <silent|slow>");
    };
    let (own, gateway): (IpAddr, SocketAddr) = (own.parse()?, gateway.parse()?);
    let endpoint = caller(own).context("own address")?;
    let began = Instant::now();
    let attempts = (0..connections.parse()?).map(|_| async {
        let connecting = endpoint.connect(gateway, "gateway")?;
        anyhow::Ok(connecting.await?)
    });
    let attempts = futures::future::join_all(attempts).await;
    let open: Vec<quinn::Connection> = attempts.into_iter().flatten().collect();
    println!("{}", serde_json::json!({ "open": open.len() }));
    let answers = if how == "slow" {
        let requests = open.iter().map(|c| slow_request(c.clone()));
        let answers = futures::future::join_all(requests).await;
        answers.into_iter().flatten().collect()
    } else {
        Vec::new()
    };
    futures::future::join_all(open.iter().map(quinn::Connection::closed)).await;
    let secs = began.elapsed().as_secs_f64();
    println!(
        "{}",
        serde_json::json!({ "all_closed_after": secs, "answers": answers })
    );
    Ok(())
}
