// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use anyhow::{anyhow, Result};
use bytes::Bytes;
use http::{Method, Request, Response, StatusCode};
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::error;

use crate::config::{GatewayConfig, RetryConfig};
use crate::middleware::{CircuitBreaker, CorsMiddleware, LoggingMiddleware, RequestIdMiddleware};
use crate::pool::ConnectionPool;
use crate::proxy::{transform_backend_path, Http3Proxy};
use crate::sse_ngauge::{is_sse_path, NGaugeStream, SseHandshake};

use crate::dashboard_server::{DashboardScope, DashboardServer};
use crate::entry::NetworkEntry;
use crate::onboarding::{GATEWAY_ADMIN_HTML, GATEWAY_PRIVATE_HTML, GATEWAY_PUBLIC_HTML};
use hypermesh_lib::{GatewayEntry, NodeId, PrivacyMode};

/// Gateway router for routing requests to backend services
pub struct GatewayRouter {
    trustchain_pool: ConnectionPool,
    blockmatrix_pool: ConnectionPool,
    caesar_pool: ConnectionPool,
    catalog_pool: ConnectionPool,
    ngauge_pool: ConnectionPool,
    trustchain_proxy: Http3Proxy,
    blockmatrix_proxy: Http3Proxy,
    caesar_proxy: Http3Proxy,
    catalog_proxy: Http3Proxy,
    ngauge_proxy: Http3Proxy,
    /// TrustChain service address (retained for health check routing)
    _trustchain_addr: SocketAddr,
    /// BlockMatrix service address (retained for health check routing)
    _blockmatrix_addr: SocketAddr,
    /// Caesar service address (retained for health check routing)
    _caesar_addr: SocketAddr,
    /// Catalog service address (retained for health check routing)
    _catalog_addr: SocketAddr,
    /// ngauge service address (retained for health check routing)
    _ngauge_addr: SocketAddr,
    entry: NetworkEntry,
    dashboard: DashboardServer,
    cors: CorsMiddleware,
    retry_config: RetryConfig,
    trustchain_breaker: Arc<CircuitBreaker>,
    blockmatrix_breaker: Arc<CircuitBreaker>,
    caesar_breaker: Arc<CircuitBreaker>,
    catalog_breaker: Arc<CircuitBreaker>,
    ngauge_breaker: Arc<CircuitBreaker>,
    /// NGauge SSE streaming endpoint state (M.6b).
    ngauge_stream: NGaugeStream,
    started: Instant,
    /// Background stub frame producer task handle.
    _ngauge_stream_task: Arc<tokio::task::JoinHandle<()>>,
}

/// How long a backend may take to show that it is up.
const HEALTH_TIMEOUT: Duration = Duration::from_secs(2);

/// Backends do not check who is asking, and neither can the gateway yet: only
/// requests that change nothing may reach them from outside.
fn only_reads(method: &Method, path: &str) -> bool {
    const LOOKUPS: [&str; 3] = [
        "/api/v1/trustchain/dns/resolve",
        "/api/v1/trustchain/certificates/validate",
        "/api/v1/trustchain/ocsp",
    ];
    method == Method::GET || (method == Method::POST && LOOKUPS.contains(&path))
}

impl GatewayRouter {
    pub async fn new(config: &GatewayConfig) -> Result<Self> {
        // Create connection pools
        let trustchain_pool = ConnectionPool::new(
            config.trustchain_addr,
            &config.trustchain_server_name,
            config.pool.max_connections,
            config.pool.idle_timeout,
        )
        .await?;

        let blockmatrix_pool = ConnectionPool::new(
            config.blockmatrix_addr,
            &config.blockmatrix_server_name,
            config.pool.max_connections,
            config.pool.idle_timeout,
        )
        .await?;

        let caesar_pool = ConnectionPool::new(
            config.caesar_addr,
            &config.caesar_server_name,
            config.pool.max_connections,
            config.pool.idle_timeout,
        )
        .await?;

        let catalog_pool = ConnectionPool::new(
            config.catalog_addr,
            &config.catalog_server_name,
            config.pool.max_connections,
            config.pool.idle_timeout,
        )
        .await?;

        let ngauge_pool = ConnectionPool::new(
            config.ngauge_addr,
            &config.ngauge_server_name,
            config.pool.max_connections,
            config.pool.idle_timeout,
        )
        .await?;

        // Create proxies
        let trustchain_proxy =
            Http3Proxy::new(trustchain_pool.clone(), config.pool.connect_timeout);

        let blockmatrix_proxy =
            Http3Proxy::new(blockmatrix_pool.clone(), config.pool.connect_timeout);

        let caesar_proxy = Http3Proxy::new(caesar_pool.clone(), config.pool.connect_timeout);

        let catalog_proxy = Http3Proxy::new(catalog_pool.clone(), config.pool.connect_timeout);

        let ngauge_proxy = Http3Proxy::new(ngauge_pool.clone(), config.pool.connect_timeout);

        // Create circuit breakers
        let trustchain_breaker = Arc::new(CircuitBreaker::new(
            5,                       // 5 failures before opening
            Duration::from_secs(30), // 30 second timeout
        ));

        let blockmatrix_breaker = Arc::new(CircuitBreaker::new(5, Duration::from_secs(30)));

        let caesar_breaker = Arc::new(CircuitBreaker::new(5, Duration::from_secs(30)));

        let catalog_breaker = Arc::new(CircuitBreaker::new(5, Duration::from_secs(30)));

        let ngauge_breaker = Arc::new(CircuitBreaker::new(5, Duration::from_secs(30)));

        // Initialize the ngauge SSE streaming endpoint and spawn its frame
        // producer. In alpha the gateway publishes stub frames; later this can
        // be wired to a real ngauge daemon feed.
        let ngauge_node = NodeId::from_public_key(b"gateway-ngauge-sse");
        let ngauge_stream = NGaugeStream::new(ngauge_node, PrivacyMode::PUBLIC);
        let ngauge_stream_task = Arc::new(ngauge_stream.spawn_stub_producer());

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

        Ok(Self {
            trustchain_pool,
            blockmatrix_pool,
            caesar_pool,
            catalog_pool,
            ngauge_pool,
            trustchain_proxy,
            blockmatrix_proxy,
            caesar_proxy,
            catalog_proxy,
            ngauge_proxy,
            _trustchain_addr: config.trustchain_addr,
            _blockmatrix_addr: config.blockmatrix_addr,
            _caesar_addr: config.caesar_addr,
            _catalog_addr: config.catalog_addr,
            _ngauge_addr: config.ngauge_addr,
            entry: NetworkEntry::new(
                config.node_socket.clone(),
                config.stoq_public_endpoint.clone(),
            ),
            dashboard,
            cors: CorsMiddleware::new(config.cors.clone()),
            retry_config: config.retry.clone(),
            trustchain_breaker,
            blockmatrix_breaker,
            caesar_breaker,
            catalog_breaker,
            ngauge_breaker,
            ngauge_stream,
            started: Instant::now(),
            _ngauge_stream_task: ngauge_stream_task,
        })
    }

    /// Attempt to handle a request as an ngauge SSE stream.
    ///
    /// Returns `Some(handshake)` when the path matches the SSE endpoint and
    /// the method is `GET`. Returns `None` to let the regular request flow
    /// proceed (including for non-GET methods on the SSE path, which will get
    /// a 405 via the standard backend route).
    pub fn try_ngauge_sse(&self, req: &Request<()>) -> Option<SseHandshake> {
        if req.method() != Method::GET {
            return None;
        }
        if !is_sse_path(req.uri().path()) {
            return None;
        }
        Some(self.ngauge_stream.handle(req.headers()))
    }

    /// Apply CORS headers to a streaming response head before transmission.
    pub fn apply_sse_cors(&self, parts: &mut http::response::Parts) {
        // Build a transient Response to reuse the existing CORS middleware,
        // then merge its headers back in. Avoids duplicating header logic.
        let mut tmp = Response::builder()
            .status(parts.status)
            .body(Bytes::new())
            .expect("static SSE CORS response always builds");
        *tmp.headers_mut() = parts.headers.clone();
        self.cors.apply_cors(&mut tmp);
        parts.headers = tmp.headers().clone();
    }

    /// Route incoming request to appropriate backend
    pub async fn route(
        &self,
        mut req: Request<()>,
        body: Option<Bytes>,
    ) -> Result<Response<Bytes>> {
        // Create logging middleware
        let logger = LoggingMiddleware::new();

        // Log request before any mutations
        logger.log_request(&req);

        // Add request ID if not present
        RequestIdMiddleware::add_request_id(req.headers_mut(), logger.request_id());

        // Handle CORS preflight
        if req.method() == Method::OPTIONS {
            let response = self.cors.handle_preflight();
            logger.log_response(&response);
            return Ok(response);
        }

        // Extract path before any mutations
        let path = req.uri().path().to_string();

        let mut response = if path == GatewayEntry::PATH {
            self.entry.answer().await?
        } else if path == "/health" {
            self.handle_health_check().await?
        } else if path == "/" || path == "/index.html" || path.starts_with("/dashboard") {
            // Serve dashboard content for root and dashboard paths
            let scope = DashboardScope::Public;
            match self
                .dashboard
                .serve("trust.hypermesh.online", &path, scope)
                .await
            {
                Some(served) => Response::builder()
                    .status(StatusCode::OK)
                    .header("content-type", &served.content_type)
                    .body(Bytes::from(served.content))
                    .map_err(|e| anyhow!("failed to build dashboard response: {e}"))?,
                None => {
                    let body =
                        json!({"error": "Not found", "message": "Dashboard content not available"});
                    Response::builder()
                        .status(StatusCode::NOT_FOUND)
                        .header("content-type", "application/json")
                        .body(Bytes::from(serde_json::to_vec(&body).unwrap_or_default()))
                        .map_err(|e| anyhow!("failed to build 404 response: {e}"))?
                }
            }
        } else if !only_reads(req.method(), &path) {
            let body = json!({
                "error": "Not forwarded",
                "message": "This gateway cannot tell who is asking, so it passes on nothing that changes something."
            });
            Response::builder()
                .status(StatusCode::FORBIDDEN)
                .header("content-type", "application/json")
                .body(Bytes::from(serde_json::to_vec(&body)?))?
        } else {
            let (proxy, breaker, backend_prefix) = self.select_backend(&path)?;

            // Check circuit breaker
            if breaker.is_open() {
                return Ok(self.service_unavailable_response());
            }

            // Transform path for backend
            let transformed_path = transform_backend_path(&path, backend_prefix);

            // Extract query before mutating URI
            let query = req.uri().query().map(|q| q.to_string());

            // Update request path
            let mut parts = req.uri().clone().into_parts();
            let path_and_query = if let Some(q) = query {
                format!("{transformed_path}?{q}")
            } else {
                transformed_path.clone()
            };
            parts.path_and_query = Some(path_and_query.parse()?);
            *req.uri_mut() = http::Uri::from_parts(parts)?;

            // Forward request with retry
            match proxy
                .forward_with_retry(
                    req,
                    body,
                    self.retry_config.max_attempts,
                    self.retry_config.base_delay,
                )
                .await
            {
                Ok(resp) => {
                    breaker.record_success();
                    resp
                }
                Err(e) => {
                    breaker.record_failure();
                    error!("Failed to forward request: {}", e);
                    self.gateway_error_response(e)
                }
            }
        };

        // Apply CORS headers
        self.cors.apply_cors(&mut response);

        // Log response
        logger.log_response(&response);

        Ok(response)
    }

    /// Select backend based on request path
    fn select_backend(&self, path: &str) -> Result<(&Http3Proxy, &Arc<CircuitBreaker>, &str)> {
        if path.starts_with("/api/v1/trustchain") {
            Ok((
                &self.trustchain_proxy,
                &self.trustchain_breaker,
                "", // Its routes carry the whole path.
            ))
        } else if path.starts_with("/api/v1/blockmatrix") {
            Ok((
                &self.blockmatrix_proxy,
                &self.blockmatrix_breaker,
                "/api/v1/blockmatrix",
            ))
        } else if path.starts_with("/api/v1/hypermesh") {
            Ok((
                &self.blockmatrix_proxy,
                &self.blockmatrix_breaker,
                "/api/v1/hypermesh",
            ))
        } else if path.starts_with("/api/v1/stoq") {
            Ok((
                &self.blockmatrix_proxy,
                &self.blockmatrix_breaker,
                "/api/v1/stoq",
            ))
        } else if path.starts_with("/api/v1/caesar") {
            Ok((&self.caesar_proxy, &self.caesar_breaker, "/api/v1/caesar"))
        } else if path.starts_with("/api/v1/catalog") {
            Ok((
                &self.catalog_proxy,
                &self.catalog_breaker,
                "/api/v1/catalog",
            ))
        } else if path.starts_with("/api/v1/ngauge") {
            Ok((&self.ngauge_proxy, &self.ngauge_breaker, "/api/v1/ngauge"))
        } else {
            Err(anyhow!("No backend found for path: {path}"))
        }
    }

    /// Which backends answer. All are asked at once, so one that is down does
    /// not hold up the answer.
    async fn handle_health_check(&self) -> Result<Response<Bytes>> {
        let pools = [
            ("trustchain", &self.trustchain_pool),
            ("blockmatrix", &self.blockmatrix_pool),
            ("caesar", &self.caesar_pool),
            ("catalog", &self.catalog_pool),
            ("ngauge", &self.ngauge_pool),
        ];
        let checks = pools.map(|(name, pool)| async move {
            let latency = tokio::time::timeout(HEALTH_TIMEOUT, pool.health_check()).await;
            let latency = latency.ok().and_then(Result::ok);
            let stats = pool.stats();
            let backend = json!({
                "status": if latency.is_some() { "up" } else { "down" },
                "latency_ms": latency.map(|l| l.as_millis()),
            });
            let statistics = json!({
                "total_connections": stats.total_connections,
                "active_connections": stats.active_connections,
                "requests_served": stats.requests_served,
            });
            (name, backend, statistics)
        });
        let mut backends = serde_json::Map::new();
        let mut statistics = serde_json::Map::new();
        for (name, backend, stats) in futures::future::join_all(checks).await {
            backends.insert(name.to_string(), backend);
            statistics.insert(name.to_string(), stats);
        }
        let response_body = json!({
            "status": "healthy",
            "backends": backends,
            "version": env!("CARGO_PKG_VERSION"),
            "uptime_seconds": self.started.elapsed().as_secs(),
            "statistics": statistics,
        });
        Ok(Response::builder()
            .status(StatusCode::OK)
            .header("content-type", "application/json")
            .body(Bytes::from(serde_json::to_vec(&response_body)?))?)
    }

    /// Create service unavailable response
    fn service_unavailable_response(&self) -> Response<Bytes> {
        let body = json!({
            "error": "Service temporarily unavailable",
            "message": "The backend service is experiencing issues. Please try again later."
        });

        Response::builder()
            .status(StatusCode::SERVICE_UNAVAILABLE)
            .header("content-type", "application/json")
            .body(Bytes::from(serde_json::to_vec(&body).unwrap_or_default()))
            .expect("response builder with valid status and headers should not fail")
    }

    /// Create gateway error response
    fn gateway_error_response(&self, error: anyhow::Error) -> Response<Bytes> {
        let body = json!({
            "error": "Gateway error",
            "message": error.to_string()
        });

        Response::builder()
            .status(StatusCode::BAD_GATEWAY)
            .header("content-type", "application/json")
            .body(Bytes::from(serde_json::to_vec(&body).unwrap_or_default()))
            .expect("response builder with valid status and headers should not fail")
    }
}
