// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Joining a network with nothing but the address of its gateway.
//!
//! The gateway says over HTTP/3 which network it belongs to and which node to
//! connect to. Its TLS certificate vouches for that answer, and the node it
//! names has to prove its id in the STOQ handshake. The answer is remembered,
//! so a node that joined once starts again without its gateway.

use std::future::poll_fn;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, ensure, Context, Result};
use h3_quinn::quinn;
use hypermesh_lib::GatewayEntry;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::CertificateDer;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::cli::{Cli, DEFAULT_NETWORK_ID};

const TIMEOUT: Duration = Duration::from_secs(10);
/// An entry is a few hundred bytes.
const MAX_ANSWER: usize = 16 * 1024;

/// What a gateway answered last.
#[derive(Serialize, Deserialize)]
struct Remembered {
    gateway: String,
    entry: GatewayEntry,
}

/// With `--gateway`, make the node it names the peer to connect to, and its
/// network ours.
pub(crate) async fn enter(cli: &mut Cli, data_dir: &Path) -> Result<()> {
    let Some(gateway) = cli.gateway.clone() else {
        return Ok(());
    };
    let file = data_dir.join("gateway_entry.json");
    let asked = tokio::time::timeout(TIMEOUT, ask(&gateway, cli.gateway_cert.as_deref())).await;
    let asked = asked.unwrap_or_else(|_| {
        let secs = TIMEOUT.as_secs();
        Err(anyhow!("no answer within {secs}s{}", want_of_ipv6()))
    });
    let entry = match asked {
        Ok(entry) => {
            remember(&file, &gateway, &entry)?;
            entry
        }
        Err(e) => {
            let entry = remembered(&file, &gateway)
                .with_context(|| format!("gateway {gateway} did not let this node in: {e:#}"))?;
            warn!("Gateway {gateway}: {e:#}. Going by what it said last");
            entry
        }
    };

    if cli.network_id == DEFAULT_NETWORK_ID {
        cli.network_id = entry.network_id.clone();
    }
    ensure!(
        cli.network_id == entry.network_id,
        "gateway {gateway} is on network {}, not {}",
        entry.network_id,
        cli.network_id
    );
    let address = resolve(&entry.stoq_endpoint).await?;
    info!(
        "Gateway {gateway}: joining network {} at {address}, node {}",
        entry.network_id, entry.node_id
    );
    cli.bootstrap.push(format!("{}@{address}", entry.node_id));
    Ok(())
}

fn remember(file: &Path, gateway: &str, entry: &GatewayEntry) -> Result<()> {
    let remembered = Remembered {
        gateway: gateway.to_string(),
        entry: entry.clone(),
    };
    let json = serde_json::to_vec_pretty(&remembered)?;
    std::fs::write(file, json).with_context(|| format!("write {}", file.display()))
}

/// What `gateway` said last, if this node was ever let in by it.
fn remembered(file: &Path, gateway: &str) -> Result<GatewayEntry> {
    let known = std::fs::read(file).context("and this node has not joined through it before")?;
    let known: Remembered =
        serde_json::from_slice(&known).with_context(|| format!("{} is damaged", file.display()))?;
    ensure!(
        known.gateway == gateway,
        "and this node joined through {} before",
        known.gateway
    );
    Ok(known.entry)
}

/// The address of `host:port`, IPv6 if it has one.
async fn resolve(host_port: &str) -> Result<SocketAddr> {
    let found = tokio::net::lookup_host(host_port).await;
    let found = found.with_context(|| format!("look up {host_port}{}", want_of_ipv6()))?;
    let address = found.min_by_key(SocketAddr::is_ipv4);
    let mut address = address.ok_or_else(|| anyhow!("{host_port} has no address"))?;
    if let IpAddr::V4(ip) = address.ip() {
        address.set_ip(ip.to_ipv6_mapped().into()); // Our sockets are IPv6.
    }
    Ok(address)
}

/// Nodes speak IPv6 only, and many homes have none: said where that is why nothing answers.
fn want_of_ipv6() -> &'static str {
    // Sends nothing, only asks the system for a way to the addresses of the internet.
    let way = UdpSocket::bind("[::]:0").and_then(|socket| socket.connect("[2000::1]:443"));
    match way {
        Ok(()) => "",
        Err(_) => {
            ". This machine has no IPv6 connection to the internet, and nodes speak nothing else"
        }
    }
}

async fn ask(gateway: &str, certificate: Option<&Path>) -> Result<GatewayEntry> {
    let (host, _) = gateway.rsplit_once(':').context("expected host:port")?;
    let host = host.trim_matches(['[', ']']);
    let mut endpoint = quinn::Endpoint::client("[::]:0".parse()?)?;
    endpoint.set_default_client_config(client_config(certificate)?);
    let connection = endpoint.connect(resolve(gateway).await?, host)?.await?;
    let (mut driver, mut requests) = h3::client::new(h3_quinn::Connection::new(connection)).await?;
    let driver = tokio::spawn(async move { poll_fn(|cx| driver.poll_close(cx)).await });

    let url = format!("https://{gateway}{}", GatewayEntry::PATH);
    let mut stream = requests
        .send_request(http::Request::get(url).body(())?)
        .await?;
    stream.finish().await?;
    let status = stream.recv_response().await?.status();
    let mut body = Vec::new();
    while let Some(chunk) = stream.recv_data().await? {
        std::io::Read::read_to_end(&mut bytes::Buf::reader(chunk), &mut body)?;
        ensure!(body.len() <= MAX_ANSWER, "it sent more than an entry");
    }
    driver.abort();
    if !status.is_success() {
        bail!("{status}: {}", String::from_utf8_lossy(&body));
    }
    serde_json::from_slice(&body).context("its answer is not an entry")
}

/// Trust the given certificate, or else the public certificate authorities.
fn client_config(certificate: Option<&Path>) -> Result<quinn::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    match certificate {
        None => roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()),
        Some(file) => {
            let certificates = CertificateDer::pem_file_iter(file)
                .with_context(|| format!("read {}", file.display()))?;
            for certificate in certificates {
                roots.add(certificate?)?;
            }
            ensure!(!roots.is_empty(), "{} holds no certificate", file.display());
        }
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls.alpn_protocols = vec![b"h3".to_vec()];
    let tls = quinn::crypto::rustls::QuicClientConfig::try_from(tls)?;
    Ok(quinn::ClientConfig::new(Arc::new(tls)))
}
