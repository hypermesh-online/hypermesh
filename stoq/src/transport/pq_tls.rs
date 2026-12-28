// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The TLS every STOQ connection runs on: version 1.3, keyed by
//! X25519MLKEM768 and by nothing else.
//!
//! The hybrid stays secret as long as either half holds, so traffic recorded
//! today is not readable by a later quantum computer. There is no classical
//! fallback: a peer that cannot do the exchange cannot connect, which is what
//! makes it certain that a connection used it.
//!
//! TLS only encrypts here. Who the peer is comes from the FALCON-1024
//! handshake, which signs [`Stream::channel_binding`](super::Stream::channel_binding)
//! of this session.

use rustls::crypto::{aws_lc_rs, CryptoProvider};
use rustls::{ClientConfig, ConfigBuilder, ServerConfig, WantsVerifier};
use std::sync::Arc;

type Builder<Side> = Result<ConfigBuilder<Side, WantsVerifier>, rustls::Error>;

const VERSIONS: &[&rustls::SupportedProtocolVersion] = &[&rustls::version::TLS13];

fn provider() -> Arc<CryptoProvider> {
    Arc::new(CryptoProvider {
        kx_groups: vec![aws_lc_rs::kx_group::X25519MLKEM768],
        ..aws_lc_rs::default_provider()
    })
}

pub fn client() -> Builder<ClientConfig> {
    ClientConfig::builder_with_provider(provider()).with_protocol_versions(VERSIONS)
}

pub fn server() -> Builder<ServerConfig> {
    ServerConfig::builder_with_provider(provider()).with_protocol_versions(VERSIONS)
}

#[cfg(test)]
#[path = "tests/pq_tls.rs"]
mod tests;
