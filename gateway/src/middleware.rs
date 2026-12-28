// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use anyhow::{Context, Result};
use http::header::{
    ACCESS_CONTROL_ALLOW_CREDENTIALS, ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS,
    ACCESS_CONTROL_ALLOW_ORIGIN, ACCESS_CONTROL_MAX_AGE, VARY,
};
use http::{HeaderMap, HeaderValue};
use std::time::Instant;
use uuid::Uuid;

use crate::config::CorsConfig;

/// Lets the websites named in the configuration, and no others, read the answers.
pub struct CorsMiddleware {
    origins: Vec<HeaderValue>,
    allowed: HeaderMap,
}

impl CorsMiddleware {
    /// Fails on a configured value that cannot stand in a header.
    pub fn new(config: &CorsConfig) -> Result<Self> {
        let value = |text: &str| {
            HeaderValue::from_str(text).with_context(|| format!("[cors] cannot use {text:?}"))
        };
        let mut allowed = HeaderMap::new();
        allowed.insert(
            ACCESS_CONTROL_ALLOW_METHODS,
            value(&config.allowed_methods.join(", "))?,
        );
        allowed.insert(
            ACCESS_CONTROL_ALLOW_HEADERS,
            value(&config.allowed_headers.join(", "))?,
        );
        allowed.insert(ACCESS_CONTROL_MAX_AGE, config.max_age.into());
        if config.allow_credentials {
            allowed.insert(
                ACCESS_CONTROL_ALLOW_CREDENTIALS,
                HeaderValue::from_static("true"),
            );
        }
        let origins = config.allowed_origins.iter().map(|origin| value(origin));
        Ok(Self {
            origins: origins.collect::<Result<_>>()?,
            allowed,
        })
    }

    /// Say in an answer that the website which asked may read it, if it may.
    pub fn apply_cors(&self, asked_by: Option<&HeaderValue>, answer: &mut HeaderMap) {
        if self.origins.is_empty() {
            return;
        }
        answer.insert(VARY, HeaderValue::from_static("Origin"));
        if let Some(origin) = asked_by.filter(|origin| self.origins.contains(origin)) {
            answer.extend(self.allowed.clone());
            answer.insert(ACCESS_CONTROL_ALLOW_ORIGIN, origin.clone());
        }
    }
}

/// Middleware for adding request IDs
pub struct RequestIdMiddleware;

impl RequestIdMiddleware {
    /// Add request ID to headers
    pub fn add_request_id(headers: &mut HeaderMap, request_id: Uuid) {
        headers.insert(
            "x-request-id",
            HeaderValue::from_str(&request_id.to_string())
                .expect("UUID string should be a valid header value"),
        );
    }

    /// Extract request ID from headers or generate new one (utility for downstream handlers)
    pub fn _get_or_create_request_id(headers: &HeaderMap) -> Uuid {
        headers
            .get("x-request-id")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| Uuid::parse_str(s).ok())
            .unwrap_or_else(Uuid::new_v4)
    }
}

/// Circuit breaker for backend failures
pub struct CircuitBreaker {
    failure_count: std::sync::atomic::AtomicUsize,
    last_failure: std::sync::RwLock<Option<Instant>>,
    threshold: usize,
    timeout: std::time::Duration,
}

impl CircuitBreaker {
    pub fn new(threshold: usize, timeout: std::time::Duration) -> Self {
        Self {
            failure_count: std::sync::atomic::AtomicUsize::new(0),
            last_failure: std::sync::RwLock::new(None),
            threshold,
            timeout,
        }
    }

    /// Check if circuit is open (failing)
    pub fn is_open(&self) -> bool {
        let count = self
            .failure_count
            .load(std::sync::atomic::Ordering::Relaxed);
        if count >= self.threshold {
            // Check if we should reset based on timeout
            if let Ok(last) = self.last_failure.read() {
                if let Some(last_time) = *last {
                    if last_time.elapsed() > self.timeout {
                        // Reset the circuit
                        self.failure_count
                            .store(0, std::sync::atomic::Ordering::Relaxed);
                        return false;
                    }
                }
            }
            true
        } else {
            false
        }
    }

    /// Record a successful request
    pub fn record_success(&self) {
        self.failure_count
            .store(0, std::sync::atomic::Ordering::Relaxed);
    }

    /// Record a failed request
    pub fn record_failure(&self) {
        self.failure_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Ok(mut last) = self.last_failure.write() {
            *last = Some(Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer_for(config: &CorsConfig, origin: &str) -> HeaderMap {
        let mut answer = HeaderMap::new();
        let origin = HeaderValue::from_str(origin).expect("test: origin");
        let cors = CorsMiddleware::new(config).expect("test: valid configuration");
        cors.apply_cors(Some(&origin), &mut answer);
        answer
    }

    #[test]
    fn only_a_named_website_may_read_the_answers() {
        let mut config = CorsConfig::default();
        assert!(answer_for(&config, "https://a.example").is_empty());
        config.allowed_origins = vec!["https://a.example".into(), "https://b.example".into()];
        let named = answer_for(&config, "https://b.example");
        assert_eq!(named[ACCESS_CONTROL_ALLOW_ORIGIN], "https://b.example");
        let other = answer_for(&config, "https://c.example");
        assert!(!other.contains_key(ACCESS_CONTROL_ALLOW_ORIGIN));
    }

    #[test]
    fn a_value_no_header_can_hold_stops_the_start() {
        let config = CorsConfig {
            allowed_origins: vec!["https://a.example\n".into()],
            ..CorsConfig::default()
        };
        assert!(CorsMiddleware::new(&config).is_err());
    }
}
