// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use anyhow::{anyhow, Context, Result};
use bytes::Bytes;
use http::{HeaderMap, Method, Request, Response, StatusCode};
use serde_json::json;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use tracing::{error, warn};

use crate::config::{GatewayConfig, RetryConfig};
use crate::middleware::{CircuitBreaker, CorsMiddleware, RequestIdMiddleware};
use crate::pool::ConnectionPool;
use crate::proxy::{transform_backend_path, Http3Proxy};
use crate::sse_ngauge::{is_sse_path, NGaugeStream, SseResponse};

use crate::dashboard_server::{DashboardScope, DashboardServer};
use crate::entry::NetworkEntry;
use crate::onboarding::{GATEWAY_ADMIN_HTML, GATEWAY_PRIVATE_HTML, GATEWAY_PUBLIC_HTML};
use hypermesh_lib::GatewayEntry;

/// A service behind the gateway, and the paths it answers.
struct Service {
    name: &'static str,
    prefixes: &'static [&'static str],
    /// Its own routes carry the whole path.
    keeps_prefix: bool,
    proxy: Http3Proxy,
    breaker: CircuitBreaker,
}

impl Service {
    fn new(
        name: &'static str,
        prefixes: &'static [&'static str],
        address: SocketAddr,
        server_name: &str,
        config: &GatewayConfig,
    ) -> Result<Self> {
        let pool = ConnectionPool::new(address, server_name, &config.pool)?;
        Ok(Self {
            name,
            prefixes,
            keeps_prefix: false,
            proxy: Http3Proxy::new(pool, config.pool.connect_timeout),
            breaker: CircuitBreaker::new(5, Duration::from_secs(30)),
        })
    }

    /// The path to ask this service for, if it is the one that answers `path`.
    fn path(&self, path: &str) -> Option<String> {
        let prefix = self.prefixes.iter().find(|prefix| {
            path.strip_prefix(**prefix)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })?;
        let prefix = if self.keeps_prefix { "" } else { prefix };
        let path = transform_backend_path(path, prefix);
        Some(if path.is_empty() { "/".into() } else { path })
    }
}

/// Gateway router for routing requests to backend services
pub struct GatewayRouter {
    services: Vec<Service>,
    entry: Arc<NetworkEntry>,
    dashboard: DashboardServer,
    cors: CorsMiddleware,
    retry_config: RetryConfig,
    ngauge_stream: Arc<NGaugeStream>,
    started: Instant,
    /// The last answer about health, and when it was given.
    health: Mutex<Option<(Instant, Response<Bytes>)>>,
}

/// How long a backend may take to show that it is up. They are close by: on the same machine, as
/// a rule. Whoever asks waits as long, if one of them is down.
const HEALTH_TIMEOUT: Duration = Duration::from_millis(500);
/// How long an answer about health is good for, so that asking often costs nothing.
const HEALTH_KEPT: Duration = Duration::from_secs(2);
/// What a page may do in a browser: use what is in it, and ask this gateway.
const PAGE_MAY: &str =
    "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; \
     connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Where a caller learns from which address it calls: what another node has to dial, and what a
/// machine at home cannot see for itself.
const ADDRESS: &str = "/api/v1/address";

/// Lookups that carry what they look up in a body.
const LOOKUPS: [&str; 2] = ["/api/v1/trustchain/dns/resolve", "/api/v1/trustchain/ocsp"];

/// Whether the body of such a request is of any use here.
pub fn takes_body(method: &Method, path: &str) -> bool {
    method == Method::POST && LOOKUPS.contains(&path)
}

/// Backends do not check who is asking, and neither can the gateway yet: only
/// requests that change nothing may reach them from outside.
fn only_reads(method: &Method, path: &str) -> bool {
    method == Method::GET || takes_body(method, path)
}

/// An answer that says why there is no other.
pub fn refusal(status: StatusCode, error: &str, message: &str) -> Response<Bytes> {
    answer(status, &json!({ "error": error, "message": message }))
}

fn answer(status: StatusCode, body: &serde_json::Value) -> Response<Bytes> {
    let mut answer = Response::new(Bytes::from(body.to_string()));
    *answer.status_mut() = status;
    let json = http::HeaderValue::from_static("application/json");
    answer
        .headers_mut()
        .insert(http::header::CONTENT_TYPE, json);
    answer
}

impl GatewayRouter {
    pub async fn new(config: &GatewayConfig) -> Result<Self> {
        let service = |name, prefixes, address, server_name: &str| {
            Service::new(name, prefixes, address, server_name, config)
        };
        let services = vec![
            Service {
                keeps_prefix: true,
                ..service(
                    "trustchain",
                    &["/api/v1/trustchain"],
                    config.trustchain_addr,
                    &config.trustchain_server_name,
                )?
            },
            service(
                "blockmatrix",
                &["/api/v1/blockmatrix", "/api/v1/hypermesh", "/api/v1/stoq"],
                config.blockmatrix_addr,
                &config.blockmatrix_server_name,
            )?,
            service(
                "caesar",
                &["/api/v1/caesar"],
                config.caesar_addr,
                &config.caesar_server_name,
            )?,
            service(
                "catalog",
                &["/api/v1/catalog"],
                config.catalog_addr,
                &config.catalog_server_name,
            )?,
            service(
                "ngauge",
                &["/api/v1/ngauge"],
                config.ngauge_addr,
                &config.ngauge_server_name,
            )?,
        ];

        // The onboarding pages are part of the program, so they never expire.
        let dashboard = DashboardServer::new(Duration::MAX);
        dashboard
            .load_defaults(
                "trust.hypermesh.online",
                "gateway-node",
                GATEWAY_PUBLIC_HTML,
                GATEWAY_PRIVATE_HTML,
                GATEWAY_ADMIN_HTML,
            )
            .await;

        let entry = Arc::new(NetworkEntry::new(
            config.node_socket.clone(),
            config.stoq_public_endpoint.clone(),
        ));
        Ok(Self {
            services,
            ngauge_stream: NGaugeStream::new(entry.clone()),
            entry,
            dashboard,
            cors: CorsMiddleware::new(&config.cors)?,
            retry_config: config.retry.clone(),
            started: Instant::now(),
            health: Mutex::default(),
        })
    }

    /// Whether a request asks for the node's load as it changes ([`Self::events`]).
    pub fn wants_events(&self, req: &Request<()>) -> bool {
        req.method() == Method::GET && is_sse_path(req.uri().path())
    }

    /// The node's load as it changes, if it tells it. `held` is let go of at the end.
    pub async fn events(
        &self,
        asked: &HeaderMap,
        held: impl Send + 'static,
    ) -> Option<SseResponse> {
        let mut events = self.ngauge_stream.open(held).await?;
        self.apply_cors(asked, &mut events.parts.headers);
        Some(events)
    }

    fn apply_cors(&self, asked: &HeaderMap, answer: &mut HeaderMap) {
        self.cors
            .apply_cors(asked.get(http::header::ORIGIN), answer);
    }

    /// Answer a request, here or by the service it is for. What took it in has put the caller's
    /// address ([`IpAddr`]) among its extensions.
    pub async fn route(&self, mut req: Request<()>, body: Option<Bytes>) -> Response<Bytes> {
        let asked = req.headers().clone();
        RequestIdMiddleware::add_request_id(req.headers_mut(), uuid::Uuid::new_v4());
        let mut answer = self.find_answer(req, body).await.unwrap_or_else(|e| {
            // What went wrong is for the log, not for the public.
            error!("{e:#}");
            refusal(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Gateway error",
                "Something went wrong here.",
            )
        });
        self.apply_cors(&asked, answer.headers_mut());
        answer
    }

    async fn find_answer(&self, req: Request<()>, body: Option<Bytes>) -> Result<Response<Bytes>> {
        let path = req.uri().path();
        if req.method() == Method::OPTIONS {
            let mut preflight = Response::new(Bytes::new());
            *preflight.status_mut() = StatusCode::NO_CONTENT;
            Ok(preflight)
        } else if path == GatewayEntry::PATH {
            self.entry.answer().await
        } else if let Some(answer) = self
            .entry
            .trust(req.method(), req.uri(), body.as_ref())
            .await
        {
            answer
        } else if let (ADDRESS, Some(caller)) = (path, req.extensions().get::<IpAddr>()) {
            let caller = caller.to_canonical();
            Ok(answer(StatusCode::OK, &json!({ "address": caller })))
        } else if path == "/health" {
            Ok(self.health().await)
        } else if path == "/" || path == "/index.html" || path.starts_with("/dashboard") {
            self.page(path).await
        } else if let Some((service, path)) = self
            .services
            .iter()
            .find_map(|service| Some((service, service.path(path)?)))
        {
            if only_reads(req.method(), req.uri().path()) {
                self.forward(service, &path, req, body).await
            } else {
                Ok(refusal(
                    StatusCode::FORBIDDEN,
                    "Not forwarded",
                    "This gateway cannot tell who is asking, so it passes on nothing that changes something.",
                ))
            }
        } else {
            Ok(refusal(
                StatusCode::NOT_FOUND,
                "Not found",
                "There is nothing here.",
            ))
        }
    }

    /// Serve dashboard content for root and dashboard paths
    async fn page(&self, path: &str) -> Result<Response<Bytes>> {
        let host = "trust.hypermesh.online";
        let page = self.dashboard.serve(host, path, DashboardScope::Public);
        let Some(page) = page.await else {
            let why = "Dashboard content not available";
            return Ok(refusal(StatusCode::NOT_FOUND, "Not found", why));
        };
        Response::builder()
            .header(http::header::CONTENT_TYPE, &page.content_type)
            .header(http::header::CONTENT_SECURITY_POLICY, PAGE_MAY)
            .header(http::header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .body(Bytes::from(page.content))
            .context("dashboard page")
    }

    async fn forward(
        &self,
        service: &Service,
        path: &str,
        mut req: Request<()>,
        body: Option<Bytes>,
    ) -> Result<Response<Bytes>> {
        if service.breaker.is_open() {
            return Ok(refusal(
                StatusCode::SERVICE_UNAVAILABLE,
                "Service temporarily unavailable",
                "The backend service is experiencing issues. Please try again later.",
            ));
        }
        let mut parts = req.uri().clone().into_parts();
        let path_and_query = match req.uri().query() {
            Some(query) => format!("{path}?{query}"),
            None => path.to_string(),
        };
        parts.path_and_query = Some(path_and_query.parse()?);
        *req.uri_mut() = http::Uri::from_parts(parts)?;

        let RetryConfig {
            max_attempts,
            base_delay,
            ..
        } = self.retry_config;
        let forwarding = service
            .proxy
            .forward_with_retry(req, body, max_attempts, base_delay);
        match forwarding.await {
            Ok(answer) => {
                service.breaker.record_success();
                Ok(answer)
            }
            Err(e) => {
                service.breaker.record_failure();
                warn!("{} did not answer: {e:#}", service.name);
                Ok(refusal(
                    StatusCode::BAD_GATEWAY,
                    "No answer",
                    "The service behind this gateway did not answer.",
                ))
            }
        }
    }

    /// Which backends answer. Asked at most once in [`HEALTH_KEPT`], whoever wants to know.
    async fn health(&self) -> Response<Bytes> {
        let mut last = self.health.lock().await;
        if let Some((given, answer)) = &*last {
            if given.elapsed() < HEALTH_KEPT {
                return answer.clone();
            }
        }
        let answer = self.ask_everybody().await;
        *last = Some((Instant::now(), answer.clone()));
        answer
    }

    /// All are asked at once, so one that is down does not hold up the answer.
    async fn ask_everybody(&self) -> Response<Bytes> {
        let checks = self.services.iter().map(|service| async move {
            // The node speaks STOQ, not HTTP/3; it is asked on its own socket.
            let began = Instant::now();
            let latency = tokio::time::timeout(HEALTH_TIMEOUT, async {
                if service.name == "blockmatrix" {
                    let up = self.entry.node_is_up().await;
                    return up.then(|| began.elapsed()).ok_or_else(|| anyhow!("down"));
                }
                service.proxy.probe().await
            });
            let latency = latency.await.ok().and_then(Result::ok);
            let status = if latency.is_some() { "up" } else { "down" };
            let latency_ms = latency.map(|l| l.as_millis() as u64);
            let found = json!({ "status": status, "latency_ms": latency_ms });
            (service.name.to_string(), found)
        });
        let backends: serde_json::Map<_, _> = futures::future::join_all(checks)
            .await
            .into_iter()
            .collect();
        // Nodes join through the node behind this gateway: without it, nobody gets in.
        let node_is_up = backends["blockmatrix"]["status"] == "up";
        let works = node_is_up || !self.entry.lets_nodes_in();
        answer(
            StatusCode::OK,
            &json!({
                "status": if works { "healthy" } else { "degraded" },
                "lets_nodes_in": node_is_up && self.entry.lets_nodes_in(),
                "backends": backends,
                "version": env!("CARGO_PKG_VERSION"),
                "uptime_seconds": self.started.elapsed().as_secs(),
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_path_belongs_to_one_service_or_none() {
        let config = GatewayConfig::default();
        let router = GatewayRouter::new(&config).await.expect("test: router");
        let found = |path: &str| {
            let mut services = router.services.iter();
            services.find_map(|service| Some((service.name, service.path(path)?)))
        };
        let whole = "/api/v1/trustchain/status".to_string();
        assert_eq!(found(&whole), Some(("trustchain", whole.clone())));
        assert_eq!(found("/api/v1/stoq/x"), Some(("blockmatrix", "/x".into())));
        assert_eq!(found("/api/v1/caesar"), Some(("caesar", "/".into())));
        assert_eq!(found("/api/v1/caesarean"), None);
        assert_eq!(found("/elsewhere"), None);
    }

    #[test]
    fn only_lookups_are_read_and_passed_on() {
        assert!(only_reads(&Method::GET, "/api/v1/trustchain/status"));
        assert!(only_reads(&Method::POST, LOOKUPS[0]) && takes_body(&Method::POST, LOOKUPS[0]));
        assert!(!only_reads(
            &Method::POST,
            "/api/v1/trustchain/dns/register"
        ));
        assert!(!takes_body(&Method::GET, LOOKUPS[0]));
    }
}
