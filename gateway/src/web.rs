// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The same answers over HTTPS on TCP, where a browser looks first.
//!
//! Every answer names the HTTP/3 address, so a browser that knows HTTP/3 goes there next. The
//! limits are the ones of the HTTP/3 server and count both together.

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result};
use bytes::{Bytes, BytesMut};
use http::header::{ALT_SVC, STRICT_TRANSPORT_SECURITY};
use http::{HeaderValue, Request, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::{Body, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use tokio_rustls::TlsAcceptor;
use tracing::{debug, info};

use crate::config::GatewayConfig;
use crate::limits::Limits;
use crate::router::{refusal, takes_body, GatewayRouter};
use crate::server::{too_large, too_many_requests, too_slow, HEAD_BYTES};
use crate::tls::load_from_files;

/// So much of a body that is too large is read and thrown away.
const DISCARDED_BYTES: usize = 4 * 1024 * 1024;

pub struct Web {
    listener: TcpListener,
    tls: TlsAcceptor,
    site: Arc<Site>,
}

struct Site {
    router: Arc<GatewayRouter>,
    limits: Arc<Limits>,
    http3: HeaderValue,
}

impl Web {
    /// Listen on `web_addr`; `None` if it is not set.
    pub async fn bind(
        config: &GatewayConfig,
        router: Arc<GatewayRouter>,
        limits: Arc<Limits>,
    ) -> Result<Option<Self>> {
        let Some(address) = config.web_addr else {
            return Ok(None);
        };
        let (certificate, key) = load_from_files(&config.cert_path, &config.key_path)?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut tls = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(certificate, key)
            .with_context(|| format!("certificate {}", config.cert_path.display()))?;
        tls.alpn_protocols = vec![b"http/1.1".to_vec()];
        let listener = TcpListener::bind(address)
            .await
            .with_context(|| format!("cannot listen on {address}"))?;
        info!("HTTPS for browsers listening on {address}");
        let http3 = format!("h3=\":{}\"; ma=86400", config.listen_addr.port());
        Ok(Some(Self {
            listener,
            tls: Arc::new(tls).into(),
            site: Arc::new(Site {
                router,
                limits,
                http3: http3.parse()?,
            }),
        }))
    }

    /// Serve callers until `stopped`, then finish what they have begun.
    pub async fn serve(self, mut stopped: watch::Receiver<bool>) {
        let mut callers = JoinSet::new();
        loop {
            tokio::select! {
                accepted = self.listener.accept() => match accepted {
                    Ok((stream, address)) => {
                        let (tls, site) = (self.tls.clone(), self.site.clone());
                        let (address, stopped) = (address.ip(), stopped.clone());
                        callers.spawn(async move {
                            if let Err(e) = site.connection(tls, stream, address, stopped).await {
                                debug!("HTTPS connection of {address}: {e:#}");
                            }
                        });
                    }
                    // Out of files, most likely: some are free again when a caller has gone.
                    Err(e) => {
                        debug!("HTTPS accept: {e}");
                        sleep(std::time::Duration::from_millis(100)).await;
                    }
                },
                Some(_) = callers.join_next() => {}
                _ = stopped.changed() => break,
            }
        }
        drop(self.listener);
        while callers.join_next().await.is_some() {}
    }
}

impl Site {
    /// One caller. However it behaves, it is gone after `idle_secs` and `deadline_secs`: a browser
    /// that wants more connects again.
    async fn connection(
        self: Arc<Self>,
        tls: TlsAcceptor,
        stream: TcpStream,
        address: IpAddr,
        mut stopped: watch::Receiver<bool>,
    ) -> Result<()> {
        let Some(_held) = self.limits.connection(address) else {
            return Ok(());
        };
        let deadline = self.limits.deadline();
        let stream = timeout(deadline, tls.accept(stream)).await;
        let stream = TokioIo::new(stream.context("handshake")??);
        let site = self.clone();
        let service = service_fn(move |request| {
            let site = site.clone();
            async move { Ok::<_, std::convert::Infallible>(site.answer(request, address).await) }
        });
        let serving = http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(deadline)
            .max_buf_size(HEAD_BYTES as usize)
            .serve_connection(stream, service);
        tokio::pin!(serving);
        tokio::select! {
            done = &mut serving => return Ok(done?),
            () = sleep(self.limits.idle()) => {}
            _ = stopped.changed() => {}
        }
        serving.as_mut().graceful_shutdown();
        timeout(deadline, serving).await.context("closing")??;
        Ok(())
    }

    async fn answer(
        &self,
        mut request: Request<Incoming>,
        address: IpAddr,
    ) -> Response<Full<Bytes>> {
        request.extensions_mut().insert(address);
        let began = Instant::now();
        let (method, path) = (request.method().clone(), request.uri().path().to_string());
        let allowed = self.limits.request(address);
        let mut answer = if allowed {
            self.find_answer(request).await
        } else {
            too_many_requests()
        };
        let headers = answer.headers_mut();
        headers.insert(ALT_SVC, self.http3.clone());
        let a_year = HeaderValue::from_static("max-age=31536000");
        headers.insert(STRICT_TRANSPORT_SECURITY, a_year);
        if allowed {
            let status = answer.status().as_u16();
            let ms = began.elapsed().as_millis() as u64;
            info!(%method, %path, status, ms, "request over HTTPS");
        }
        answer.map(Full::new)
    }

    async fn find_answer(&self, request: Request<Incoming>) -> Response<Bytes> {
        let (head, body) = request.into_parts();
        let reads_body = takes_body(&head.method, head.uri.path());
        let request = Request::from_parts(head, ());
        if self.router.wants_events(&request) {
            return refusal(
                StatusCode::NOT_IMPLEMENTED,
                "Only over HTTP/3",
                "Measurements are streamed over HTTP/3 only.",
            );
        }
        if !reads_body {
            return self.router.route(request, None).await;
        }
        let reading = read_body(body, self.limits.body_bytes());
        match timeout(self.limits.deadline(), reading).await {
            Ok(Ok(Some(body))) => self.router.route(request, Some(body)).await,
            Ok(Ok(None)) => too_large(),
            Ok(Err(_)) => refusal(
                StatusCode::BAD_REQUEST,
                "Broken off",
                "The request did not arrive whole.",
            ),
            Err(_) => too_slow(),
        }
    }
}

/// The body, or nothing if it is larger than `limit`. The rest is read all the same: a caller whose
/// connection closes while it is still sending never sees the answer.
async fn read_body<B>(mut body: B, limit: usize) -> Result<Option<Bytes>, B::Error>
where
    B: Body<Data = Bytes> + Unpin,
{
    let (mut kept, mut seen) = (BytesMut::new(), 0);
    while let Some(frame) = body.frame().await {
        let Ok(data) = frame?.into_data() else {
            continue;
        };
        seen += data.len();
        if seen > DISCARDED_BYTES {
            break;
        }
        if seen <= limit {
            kept.extend_from_slice(&data);
        }
    }
    Ok((seen <= limit).then(|| kept.freeze()))
}
