// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Takes in callers over HTTP/3, holds them to the limits, and hands their requests to the router.

use std::future::Future;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use bytes::{Buf, Bytes};
use h3::server::{RequestResolver, RequestStream};
use h3_quinn::quinn::{self, Incoming, VarInt};
use http::{HeaderValue, Response, StatusCode};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::timeout;
use tracing::{debug, info, warn};

use crate::config::GatewayConfig;
use crate::limits::{Held, Limits};
use crate::router::{refusal, takes_body, GatewayRouter};
use crate::sse_ngauge::SseResponse;
use crate::tls::load_from_files;

/// Largest head of a request.
pub(crate) const HEAD_BYTES: u64 = 16 * 1024;
/// Requests a connection may have open at once.
const REQUESTS_AT_ONCE: u32 = 100;
/// Unread bytes held for a connection.
const UNREAD_BYTES: u32 = 256 * 1024;
/// How often callers that are gone are forgotten, and refusals reported.
const TIDY: Duration = Duration::from_secs(10);
/// Time for the end of a request to come in after its answer went out.
const LAST_WORD: Duration = Duration::from_secs(1);
/// Time to finish what was begun when the gateway is told to stop.
pub const DRAIN: Duration = Duration::from_secs(5);

type Stream = RequestStream<h3_quinn::BidiStream<Bytes>, Bytes>;

pub struct Server {
    endpoint: quinn::Endpoint,
    router: Arc<GatewayRouter>,
    limits: Arc<Limits>,
}

impl Server {
    /// Listen on the configured address with the configured certificate.
    pub fn bind(
        config: &GatewayConfig,
        router: Arc<GatewayRouter>,
        limits: Arc<Limits>,
    ) -> Result<Arc<Self>> {
        let (certificate, key) = load_from_files(&config.cert_path, &config.key_path)?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut tls = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(certificate, key)
            .with_context(|| format!("certificate {}", config.cert_path.display()))?;
        tls.alpn_protocols = vec![b"h3".to_vec()];
        let tls = quinn::crypto::rustls::QuicServerConfig::try_from(tls)?;
        let mut quic = quinn::ServerConfig::with_crypto(Arc::new(tls));
        let mut transport = quinn::TransportConfig::default();
        transport
            .max_concurrent_bidi_streams(REQUESTS_AT_ONCE.into())
            .receive_window(UNREAD_BYTES.into());
        quic.transport_config(Arc::new(transport));
        let endpoint = quinn::Endpoint::server(quic, config.listen_addr)
            .with_context(|| format!("cannot listen on {}", config.listen_addr))?;
        info!("HTTP/3 server listening on {}", config.listen_addr);
        Ok(Arc::new(Self {
            endpoint,
            router,
            limits,
        }))
    }

    /// Serve callers until `stop`, then finish what they have begun.
    pub async fn serve(self: Arc<Self>, stop: impl Future<Output = ()>) {
        let (stopping, stopped) = watch::channel(false);
        let mut tidy = tokio::time::interval(TIDY);
        tokio::pin!(stop);
        loop {
            tokio::select! {
                incoming = self.endpoint.accept() => match incoming {
                    Some(incoming) => self.admit(incoming, &stopped),
                    None => break,
                },
                _ = tidy.tick() => match self.limits.tidy() {
                    0 => {}
                    refused => warn!("Refused {refused} requests and connections beyond the limits"),
                },
                () = &mut stop => break,
            }
        }
        info!("Stopping: no new callers, finishing what was begun");
        self.endpoint.set_server_config(None);
        let _ = stopping.send(true);
        let _ = timeout(DRAIN, self.endpoint.wait_idle()).await;
        self.endpoint.close(VarInt::from_u32(0), b"shutdown");
        let _ = timeout(Duration::from_secs(1), self.endpoint.wait_idle()).await;
    }

    fn admit(self: &Arc<Self>, incoming: Incoming, stopped: &watch::Receiver<bool>) {
        let address = incoming.remote_address().ip();
        if self.limits.crowded(address) && incoming.may_retry() {
            // Fails only for a caller that has already been asked.
            let _ = incoming.retry();
            return;
        }
        let Some(held) = self.limits.connection(address) else {
            return incoming.refuse();
        };
        let (server, stopped) = (self.clone(), stopped.clone());
        tokio::spawn(async move {
            if let Err(e) = server.connection(incoming, held, address, stopped).await {
                debug!("Connection of {address}: {e:#}");
            }
        });
    }

    async fn connection(
        self: Arc<Self>,
        incoming: Incoming,
        _held: Held,
        address: IpAddr,
        mut stopped: watch::Receiver<bool>,
    ) -> Result<()> {
        let deadline = self.limits.deadline();
        let quic = timeout(deadline, incoming).await.context("handshake")??;
        let mut http = h3::server::builder();
        http.max_field_section_size(HEAD_BYTES);
        let building = http.build(h3_quinn::Connection::new(quic.clone()));
        let mut http = timeout(deadline, building).await.context("greeting")??;
        let mut requests = JoinSet::new();
        loop {
            tokio::select! {
                next = http.accept() => match next? {
                    Some(request) => {
                        requests.spawn(self.clone().request(request, address));
                    }
                    None => return Ok(()),
                },
                Some(_) = requests.join_next() => {}
                () = tokio::time::sleep(self.limits.idle()), if requests.is_empty() => break,
                _ = stopped.changed() => break,
            }
        }
        // Tell the caller that nothing more is taken, and let it have the answers it waits for.
        http.shutdown(0).await?;
        while requests.join_next().await.is_some() {}
        let _ = timeout(Duration::from_secs(1), quic.closed()).await;
        Ok(())
    }

    async fn request(
        self: Arc<Self>,
        request: RequestResolver<h3_quinn::Connection, Bytes>,
        address: IpAddr,
    ) {
        if let Err(e) = self.answer(request, address).await {
            debug!("Request of {address}: {e:#}");
        }
    }

    async fn answer(
        &self,
        request: RequestResolver<h3_quinn::Connection, Bytes>,
        address: IpAddr,
    ) -> Result<()> {
        let deadline = self.limits.deadline();
        let resolving = timeout(deadline, request.resolve_request());
        let (mut request, mut stream) = resolving.await.context("no request in time")??;
        request.extensions_mut().insert(address);
        let began = Instant::now();
        let (method, path) = (request.method().clone(), request.uri().path().to_string());
        let answer = if !self.limits.request(address) {
            let answer = too_many_requests();
            return timeout(deadline, send(&mut stream, answer)).await?;
        } else if self.router.wants_events(&request) {
            let Some(held) = self.limits.stream(address) else {
                return timeout(deadline, send(&mut stream, too_many_requests())).await?;
            };
            match self.router.events(request.headers(), held).await {
                Some(events) => return send_events(&mut stream, events, deadline).await,
                None => refusal(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "No measurements",
                    "The node behind this gateway does not tell how busy it is.",
                ),
            }
        } else if takes_body(&method, &path) {
            let reading = read_body(&mut stream, self.limits.body_bytes());
            match timeout(deadline, reading).await {
                Ok(Ok(Some(body))) => self.router.route(request, Some(body)).await,
                Ok(Ok(None)) => too_large(),
                Ok(Err(broken)) => return Err(broken),
                Err(_) => too_slow(),
            }
        } else {
            self.router.route(request, None).await
        };
        let status = answer.status().as_u16();
        timeout(deadline, send(&mut stream, answer)).await??;
        let ms = began.elapsed().as_millis() as u64;
        info!(%method, %path, status, ms, "request");
        // Told to stop before it has said all, a caller may take the answer for a broken one.
        let _ = timeout(LAST_WORD, stream.recv_data()).await;
        Ok(())
    }
}

pub(crate) fn too_large() -> Response<Bytes> {
    refusal(
        StatusCode::PAYLOAD_TOO_LARGE,
        "Too large",
        "No request to this gateway needs that much.",
    )
}

pub(crate) fn too_slow() -> Response<Bytes> {
    refusal(
        StatusCode::REQUEST_TIMEOUT,
        "Too slow",
        "The request was not finished in time.",
    )
}

pub(crate) fn too_many_requests() -> Response<Bytes> {
    let mut answer = refusal(
        StatusCode::TOO_MANY_REQUESTS,
        "Too many requests",
        "Ask again in a second, and less often.",
    );
    let headers = answer.headers_mut();
    headers.insert(http::header::RETRY_AFTER, HeaderValue::from_static("1"));
    answer
}

/// The body, or `None` if it is larger than allowed.
async fn read_body(stream: &mut Stream, most: usize) -> Result<Option<Bytes>> {
    let mut body = Vec::new();
    while let Some(mut part) = stream.recv_data().await? {
        if body.len() + part.remaining() > most {
            return Ok(None);
        }
        body.extend_from_slice(&part.copy_to_bytes(part.remaining()));
    }
    Ok(Some(body.into()))
}

/// Send the whole answer. Whatever the caller still wanted to say is not read: letting go of the
/// stream tells it so. (`stop_sending` would panic after a read that was given up.)
async fn send(stream: &mut Stream, answer: Response<Bytes>) -> Result<()> {
    let (head, body) = answer.into_parts();
    stream.send_response(Response::from_parts(head, ())).await?;
    stream.send_data(body).await?;
    stream.finish().await?;
    Ok(())
}

/// Pass events on as they come, until there are no more or the caller no longer takes them.
async fn send_events(stream: &mut Stream, events: SseResponse, deadline: Duration) -> Result<()> {
    let SseResponse { parts, mut chunks } = events;
    stream
        .send_response(Response::from_parts(parts, ()))
        .await?;
    while let Some(event) = chunks.recv().await {
        timeout(deadline, stream.send_data(event)).await??;
    }
    stream.finish().await?;
    Ok(())
}
