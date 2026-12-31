// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use anyhow::{ensure, Context, Result};
use bytes::{Buf, Bytes};
use h3::client::SendRequest;
use http::{Request, Response, Uri};
use std::time::Duration;
use tracing::{debug, warn};

use crate::pool::ConnectionPool;

/// No answer of a service behind the gateway is larger.
const LARGEST_ANSWER: usize = 8 * 1024 * 1024;

/// HTTP/3 proxy for forwarding requests to backend servers
pub struct Http3Proxy {
    pool: ConnectionPool,
    timeout: Duration,
}

impl Http3Proxy {
    pub fn new(pool: ConnectionPool, timeout: Duration) -> Self {
        Self { pool, timeout }
    }

    /// How long the service takes to greet a new caller.
    pub async fn probe(&self) -> Result<Duration> {
        self.pool.probe().await
    }

    /// Forward a request to the backend server
    pub async fn forward_request(
        &self,
        req: Request<()>,
        body: Option<Bytes>,
    ) -> Result<Response<Bytes>> {
        let mut open = self.pool.get_connection().await?;
        let heard = open.heard();
        let answer = Self::send_h3_request(&mut open.requests, req, body);
        match tokio::time::timeout(self.timeout, answer).await {
            Ok(answer) => answer,
            Err(late) => {
                if open.heard() == heard {
                    open.give_up();
                }
                Err(late).context("no answer in time")
            }
        }
    }

    /// Send HTTP/3 request to backend
    async fn send_h3_request(
        requests: &mut SendRequest<h3_quinn::OpenStreams, Bytes>,
        req: Request<()>,
        body: Option<Bytes>,
    ) -> Result<Response<Bytes>> {
        let mut stream = requests.send_request(req).await?;
        let said = async {
            if let Some(data) = body {
                stream.send_data(data).await?;
            }
            stream.finish().await
        };
        // Fails if the backend needed no more. Then its answer is on the way all the same.
        let _ = said.await;

        let resp = stream.recv_response().await?;
        let mut body = Vec::new();
        while let Some(mut chunk) = stream.recv_data().await? {
            ensure!(
                body.len() + chunk.remaining() <= LARGEST_ANSWER,
                "the answer is larger than {LARGEST_ANSWER} bytes"
            );
            body.extend_from_slice(&chunk.copy_to_bytes(chunk.remaining()));
        }
        Ok(resp.map(|()| Bytes::from(body)))
    }

    /// Forward with retry logic
    pub async fn forward_with_retry(
        &self,
        req: Request<()>,
        body: Option<Bytes>,
        max_attempts: u32,
        base_delay: Duration,
    ) -> Result<Response<Bytes>> {
        let mut attempt = 0;
        let mut delay = base_delay;

        loop {
            attempt += 1;

            match self.forward_request(req.clone(), body.clone()).await {
                Ok(response) => {
                    debug!("Request forwarded successfully on attempt {}", attempt);
                    return Ok(response);
                }
                Err(e) if attempt < max_attempts => {
                    warn!(
                        "Request failed on attempt {}/{}: {:#}. Retrying in {:?}",
                        attempt, max_attempts, e, delay
                    );
                    tokio::time::sleep(delay).await;
                    delay = delay.saturating_mul(2);
                }
                Err(e) => return Err(e),
            }
        }
    }
}

/// Helper to transform backend paths
pub fn transform_backend_path(original_path: &str, backend_prefix: &str) -> String {
    // Remove the /api/v1/{service} prefix for backend
    if let Some(stripped) = original_path.strip_prefix(backend_prefix) {
        stripped.to_string()
    } else {
        original_path.to_string()
    }
}

/// Helper to build backend URI (utility for proxy routing)
pub fn _build_backend_uri(
    original_uri: &Uri,
    backend_host: &str,
    transformed_path: &str,
) -> Result<Uri> {
    let mut parts = original_uri.clone().into_parts();

    // Set scheme
    parts.scheme = Some(http::uri::Scheme::HTTPS);

    // Set authority (host:port)
    parts.authority = Some(backend_host.parse()?);

    // Set path and query
    let path_and_query = if let Some(query) = original_uri.query() {
        format!("{transformed_path}?{query}")
    } else {
        transformed_path.to_string()
    };

    parts.path_and_query = Some(path_and_query.parse()?);

    Ok(Uri::from_parts(parts)?)
}
