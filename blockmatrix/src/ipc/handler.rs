// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Request dispatch for the IPC server.
//!
//! Handlers are registered by method name and invoked on incoming requests.

use crate::auth::{Capability, CapabilityToken, CapabilityTokenIssuer, RevocationRegistry};
use crate::ipc::handlers::auth::CAPABILITY_DENIED;
use crate::ipc::handlers::capability_registry;
use crate::ipc::params;
use crate::ipc::protocol::{RpcError, RpcRequest, RpcResponse, METHOD_NOT_FOUND};
use base64::Engine;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tracing::warn;

/// Async handler function signature.
///
/// Receives JSON params, returns JSON result or an `RpcError`.
pub type HandlerFn = Arc<
    dyn Fn(
            serde_json::Value,
        ) -> Pin<Box<dyn Future<Output = Result<serde_json::Value, RpcError>> + Send>>
        + Send
        + Sync,
>;

/// The same for a method that moves a file: it gets the bytes that came after the request, and
/// returns those that go after its answer.
pub type CarrierFn = Arc<
    dyn Fn(
            serde_json::Value,
            Vec<u8>,
        )
            -> Pin<Box<dyn Future<Output = Result<(serde_json::Value, Vec<u8>), RpcError>> + Send>>
        + Send
        + Sync,
>;

/// Phase K.2 — capability enforcement context.
///
/// Holds the daemon's token-verification dependencies. Constructed and
/// installed on a [`RequestHandler`] only when
/// `state.capability_token_issuer.is_some()`. When this is `None`,
/// dispatch skips token validation entirely (alpha-default inert).
#[derive(Clone)]
pub struct CapabilityContext {
    /// FALCON-1024 verifier key — daemon's pubkey, the same key the
    /// issuer signs with.
    daemon_pubkey: Vec<u8>,
    /// Revocation registry consulted on every request.
    revocation_registry: Arc<RevocationRegistry>,
}

impl CapabilityContext {
    /// Construct a context from the daemon's issuer + revocation registry.
    pub fn new(
        issuer: &CapabilityTokenIssuer,
        revocation_registry: Arc<RevocationRegistry>,
    ) -> Self {
        Self {
            daemon_pubkey: issuer.daemon_pubkey().to_vec(),
            revocation_registry,
        }
    }

    /// Validate a base64-encoded token against the configured policy.
    ///
    /// Returns `Ok(())` when the token is signed by the daemon, not
    /// expired, not revoked, and grants `required`. Returns
    /// [`CAPABILITY_DENIED`] [`RpcError`] on any failure.
    pub async fn validate(&self, token_b64: &str, required: Capability) -> Result<(), RpcError> {
        // Decode base64 → JSON bytes → CapabilityToken.
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(token_b64)
            .map_err(|e| RpcError {
                code: CAPABILITY_DENIED,
                message: format!("capability_token base64 decode failed: {e}"),
                data: None,
            })?;
        let token: CapabilityToken = serde_json::from_slice(&bytes).map_err(|e| RpcError {
            code: CAPABILITY_DENIED,
            message: format!("capability_token JSON decode failed: {e}"),
            data: None,
        })?;

        // Signature.
        if !token.verify(&self.daemon_pubkey) {
            return Err(RpcError {
                code: CAPABILITY_DENIED,
                message: "capability_token signature verification failed".into(),
                data: None,
            });
        }
        // Expiry.
        if token.is_expired() {
            return Err(RpcError {
                code: CAPABILITY_DENIED,
                message: "capability_token expired".into(),
                data: None,
            });
        }
        // Revocation.
        if self.revocation_registry.is_revoked(&token.session_id).await {
            return Err(RpcError {
                code: CAPABILITY_DENIED,
                message: format!(
                    "capability_token session {} has been revoked",
                    token.session_id
                ),
                data: None,
            });
        }
        // Scope.
        if !token.allows(&required) {
            return Err(RpcError {
                code: CAPABILITY_DENIED,
                message: format!(
                    "capability_token scope {:?} does not grant required {:?}",
                    token.capabilities, required
                ),
                data: None,
            });
        }
        Ok(())
    }
}

/// Dispatches incoming RPC requests to registered handlers.
#[derive(Default)]
pub struct RequestHandler {
    handlers: HashMap<String, HandlerFn>,
    carriers: HashMap<String, CarrierFn>,
    /// Phase K.2 — optional capability enforcement. When `Some`, every
    /// dispatch consults [`capability_registry::required_capability`]
    /// for the method and validates the request's `capability_token`.
    /// When `None`, dispatch skips token enforcement (alpha-default
    /// inert behavior, preserving the localhost-only IPC contract).
    capability_context: Option<CapabilityContext>,
}

impl std::fmt::Debug for RequestHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RequestHandler")
            .field("methods", &self.methods())
            .field("capability_enforcement", &self.capability_context.is_some())
            .finish()
    }
}

impl RequestHandler {
    /// Create an empty handler registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a handler for the given method name.
    pub fn register(&mut self, method: &str, handler: HandlerFn) {
        self.handlers.insert(method.to_string(), handler);
    }

    /// Register a handler for a method that moves a file.
    pub fn register_carrier(&mut self, method: &str, carrier: CarrierFn) {
        self.carriers.insert(method.to_string(), carrier);
    }

    /// Forget every method but these.
    pub fn only(mut self, methods: &[&str]) -> Self {
        let stays = |name: &String| methods.contains(&name.as_str());
        self.handlers.retain(|name, _| stays(name));
        self.carriers.retain(|name, _| stays(name));
        self
    }

    /// Whether a file may come with a request for `method`.
    pub fn takes_bytes(&self, method: &str) -> bool {
        self.carriers.contains_key(method)
    }

    /// Phase K.2 — install capability enforcement. After this, every
    /// dispatched request must carry a valid `capability_token` whose
    /// granted scope is at least the method's
    /// [`capability_registry::required_capability`].
    pub fn set_capability_context(&mut self, ctx: CapabilityContext) {
        self.capability_context = Some(ctx);
    }

    /// True when capability enforcement is installed (alpha-default off).
    pub fn capability_enforcement_enabled(&self) -> bool {
        self.capability_context.is_some()
    }

    /// Return the names of all registered methods.
    pub fn methods(&self) -> Vec<&str> {
        let methods = self.handlers.keys().chain(self.carriers.keys());
        methods.map(String::as_str).collect()
    }

    /// Answer a request that comes with no file and wants none.
    pub async fn dispatch(&self, request: RpcRequest) -> RpcResponse {
        self.carry(request, Vec::new()).await.0
    }

    /// Answer a request and the bytes that came after it; returns those that go after the answer.
    ///
    /// When capability enforcement is enabled, the request's
    /// `capability_token` is validated *before* the handler is invoked.
    pub async fn carry(&self, request: RpcRequest, bytes: Vec<u8>) -> (RpcResponse, Vec<u8>) {
        let id = request.id.clone();
        match self.answer(request, bytes).await {
            Ok((result, bytes)) => {
                let mut response = RpcResponse::success(id, result);
                response.bytes = (!bytes.is_empty()).then_some(bytes.len() as u64);
                (response, bytes)
            }
            Err(refused) => (RpcResponse::refusal(id, plainly(refused)), Vec::new()),
        }
    }

    async fn answer(
        &self,
        request: RpcRequest,
        bytes: Vec<u8>,
    ) -> Result<(serde_json::Value, Vec<u8>), RpcError> {
        let method = request.method.as_str();
        self.check_capability(method, request.capability_token.as_deref())
            .await?;
        if let Some(carrier) = self.carriers.get(method) {
            params::check(method, &request.params)?;
            return carrier(request.params, bytes).await;
        }
        let handler = self.handlers.get(method).ok_or_else(|| RpcError {
            code: METHOD_NOT_FOUND,
            message: format!("method not found: {method}"),
            data: None,
        })?;
        params::check(method, &request.params)?;
        Ok((handler(request.params).await?, Vec::new()))
    }

    /// Phase K.2 — capability enforcement (alpha-default inert).
    async fn check_capability(&self, method: &str, token: Option<&str>) -> Result<(), RpcError> {
        let Some(context) = &self.capability_context else {
            return Ok(());
        };
        if capability_registry::always_public(method) {
            return Ok(());
        }
        let required = capability_registry::required_capability(method);
        let token = token.ok_or_else(|| RpcError {
            code: CAPABILITY_DENIED,
            message: format!(
                "method '{method}' requires capability {required:?} but no capability_token was \
                 supplied"
            ),
            data: None,
        })?;
        context.validate(token, required).await
    }
}

/// What the system says when there is no room: on the disk, or in its owner's share of it.
const DISK_FULL: [&str; 2] = ["(os error 28)", "(os error 122)"];

/// A full disk can show at any file. Whoever asked needs to hear what to do, not at which.
fn plainly(refused: RpcError) -> RpcError {
    if !DISK_FULL.iter().any(|sign| refused.message.contains(sign)) {
        return refused;
    }
    warn!("The disk is full: {}", refused.message);
    RpcError {
        message: "the disk of this node is full: make room on it, then try again".to_string(),
        ..refused
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::protocol::INVALID_PARAMS;

    #[tokio::test]
    async fn test_dispatch_known_method() {
        let mut handler = RequestHandler::new();
        handler.register(
            "ping",
            Arc::new(|_params| Box::pin(async { Ok(serde_json::json!("pong")) })),
        );

        let req = RpcRequest::new("ping", serde_json::json!(null));
        let resp = handler.dispatch(req).await;
        assert!(resp.error.is_none());
        assert_eq!(
            resp.result.expect("test: result present"),
            serde_json::json!("pong")
        );
    }

    #[tokio::test]
    async fn test_dispatch_unknown_method() {
        let handler = RequestHandler::new();
        let req = RpcRequest::new("nonexistent", serde_json::json!(null));
        let resp = handler.dispatch(req).await;
        assert!(resp.result.is_none());
        let err = resp.error.expect("test: error present");
        assert_eq!(err.code, METHOD_NOT_FOUND);
    }

    #[tokio::test]
    async fn test_dispatch_handler_error() {
        let mut handler = RequestHandler::new();
        handler.register(
            "fail",
            Arc::new(|_params| {
                Box::pin(async {
                    Err(RpcError {
                        code: INVALID_PARAMS,
                        message: "bad params".to_string(),
                        data: None,
                    })
                })
            }),
        );

        let req = RpcRequest::new("fail", serde_json::json!(null));
        let resp = handler.dispatch(req).await;
        assert!(resp.result.is_none());
        let err = resp.error.expect("test: error present");
        assert_eq!(err.code, INVALID_PARAMS);
        assert_eq!(err.message, "bad params");
    }

    #[test]
    fn a_full_disk_is_named_and_not_the_file_it_showed_at() {
        let full = std::io::Error::from_raw_os_error(28);
        let of = |message: String| RpcError {
            code: INVALID_PARAMS,
            message,
            data: None,
        };
        let told = plainly(of(format!("store: write /var/lib/x/shard: {full}")));
        assert!(told.message.starts_with("the disk of this node is full"));
        assert_eq!(told.code, INVALID_PARAMS);
        assert_eq!(plainly(of("no such asset".into())).message, "no such asset");
    }
}
