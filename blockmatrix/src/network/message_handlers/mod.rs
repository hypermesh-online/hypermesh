// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Peer message dispatch and block/shard/sync handlers.
//!
//! Split into submodules to keep each file under 500 lines:
//! - `protocol`: wire-protocol tag bytes
//! - `peer_connection`: incoming connection routing, handshake, message loop, dispatch
//! - `attestation_handlers`: S3.4 mirror-attestation submission (send + receive)
//! - `sync_and_reflection`: sync messages, reflector registration, shard/transfer/DNS/invite/etc.
//! - `distributed_ca`: distributed CA key share + threshold signing
//! - `message_utils`: sync reply, DNS peer resolution, metrics, gossip

mod asset_chain_handlers;
mod attestation_handlers;
mod distributed_ca;
mod dns_protocol;
mod message_utils;
mod peer_connection;
mod protocol;
mod sync_and_reflection;
mod transfer_handlers;

// Wire-protocol tags — re-exported for other crate modules that drive sends.
#[allow(unused_imports)]
pub(crate) use protocol::{
    TAG_BLOCK_FETCH_REQUEST, TAG_CA_KEY_SHARE, TAG_CA_SIGN_REQUEST, TAG_CA_SIGN_RESPONSE,
    TAG_DIRECT_MESSAGE, TAG_DNS_QUERY, TAG_DNS_RESOLVE, TAG_DNS_RESOLVE_RESPONSE, TAG_DNS_RESPONSE,
    TAG_KEY_ROTATION, TAG_METRICS, TAG_MIRROR_ATTEST, TAG_SHARD_ANNOUNCE, TAG_SHARD_FETCH,
    TAG_SHARD_SEND, TAG_SHARE_INVITE, TAG_SYNC_MESSAGE, TAG_TRANSFER, TAG_TRANSFER_LOCK,
    TAG_TRANSFER_REGISTER_ACK, TAG_TRANSFER_REGISTER_REQ, TAG_TRANSFER_RELEASE,
    TAG_TRANSFER_ROLLBACK,
};

pub use protocol::TAG_GOSSIP;

// Distributed DNS wire types — used by the resolver and the H.1 query handler.
pub use dns_protocol::{select_canonical, DistributedDnsQuery, DistributedDnsResponse};

// Public entry points used by the network module.
#[allow(unused_imports)]
pub(crate) use peer_connection::{
    dispatch_message, handle_incoming_connection, run_peer_message_loop, LocalNode,
};

// The dispatch auth gate as a testable predicate — the single source of truth
// for which wire tags may only be handled for an authenticated same-network
// peer.
pub use peer_connection::message_requires_auth;

// S3.4 mirror-attestation send path — used by a mirror to submit its
// attestation to the peer it fetched from.
pub use attestation_handlers::send_mirror_attestation;

// D3 presented-asset-chain send path — used by `asset_presenter`.
pub(super) use asset_chain_handlers::present_asset_chain;

// DNS network fallback used by the DNS resolver.
pub use message_utils::{distributed_dns_resolve, resolve_from_network};
