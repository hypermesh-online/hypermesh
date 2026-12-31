// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Wire-protocol tag bytes used by peer messages.

// ── Wire-protocol tag bytes ──────────────────────────────────────────

/// How long a message with this tag may be. Only shards and asset chains are large; what is said
/// about them is not, and is kept or made into something larger.
pub(crate) fn largest_message(tag: u8) -> usize {
    match tag {
        TAG_SHARD_SEND | TAG_ASSET_CHAIN => crate::network::MAX_PEER_MESSAGE_BYTES,
        _ => 1024 * 1024,
    }
}

/// Shard send (store a shard on this node).
pub(crate) const TAG_SHARD_SEND: u8 = 0x01;
/// Shard fetch (retrieve a shard from this node).
pub(crate) const TAG_SHARD_FETCH: u8 = 0x02;
// 0x03 announced whole blocks and 0x11 asked for them. Nodes no longer send or
// accept either; the values stay unused so that an older node is not misread.
/// Sync / reflector message.
pub(crate) const TAG_SYNC_MESSAGE: u8 = 0x10;
/// Shard availability announcement (consumer-becomes-provider, R12).
pub(crate) const TAG_SHARD_ANNOUNCE: u8 = 0x04;
/// Share invite (P2P file sharing).
pub(crate) const TAG_SHARE_INVITE: u8 = 0x05;
/// Direct message (P2P encrypted messaging).
pub(crate) const TAG_DIRECT_MESSAGE: u8 = 0x06;
/// Cross-network asset transfer request/response.
pub(crate) const TAG_TRANSFER: u8 = 0x07;
/// Gossip protocol message.
pub const TAG_GOSSIP: u8 = 0x20;
/// ngauge metrics frame (JSON), pushed to linked peers.
pub const TAG_METRICS: u8 = 0x21;
/// CA key share distribution (distributed CA).
pub(crate) const TAG_CA_KEY_SHARE: u8 = 0x30;
/// Threshold signing request (distributed CA).
pub(crate) const TAG_CA_SIGN_REQUEST: u8 = 0x31;
/// Threshold signing response (distributed CA).
pub(crate) const TAG_CA_SIGN_RESPONSE: u8 = 0x32;
/// CRL fetch request (federated revocation lookup, Phase F.2).
pub(crate) const TAG_CRL_REQUEST: u8 = 0x33;
/// CRL fetch response (federated revocation lookup, Phase F.2).
pub(crate) const TAG_CRL_RESPONSE: u8 = 0x34;

// 0x08 announced a change of a node's key; the public key itself shows it now. 0x09, 0x0A, 0x50 and 0x51 asked for names; `TAG_CERTIFICATE` does that now.

// ── Phase G.1: cross-network transfer choreography ───────────────────
//
// The plan reserved 0x10-0x14, but 0x10 (TAG_SYNC_MESSAGE) and 0x11
// (formerly block requests) are already in use. Phase G.1 instead uses
// the next free contiguous range, 0x40-0x44, for the five transfer
// wire tags. Slots 0x40-0x44 are documented in
// `gateway::transfer_protocol` and routed in `peer_connection.rs`.

/// Cross-network transfer: source-side broadcast that an asset has been
/// locked and is being prepared for migration to the target chain.
pub(crate) const TAG_TRANSFER_LOCK: u8 = 0x40;
/// Cross-network transfer: source-side request to register the asset on
/// the target chain (carries shard manifest + lock proof).
pub(crate) const TAG_TRANSFER_REGISTER_REQ: u8 = 0x41;
/// Cross-network transfer: target-side acknowledgement that the asset
/// has been registered on the target chain (carries target block hash).
pub(crate) const TAG_TRANSFER_REGISTER_ACK: u8 = 0x42;
/// Cross-network transfer: source-side broadcast that the lock has been
/// released and the transfer is complete (carries target block hash).
pub(crate) const TAG_TRANSFER_RELEASE: u8 = 0x43;
/// Cross-network transfer: rollback notification (timeout or rejection)
/// — both sides should restore pre-transfer state.
pub(crate) const TAG_TRANSFER_ROLLBACK: u8 = 0x44;

// ── Phase A2: shard-locate (upstream tracker fallback) ────────────────
//
// The torrent/DNS mirror model resolves shard locations in two layers:
// live mirrors (`ShardLocationIndex`, populated by `TAG_SHARD_ANNOUNCE`)
// and canonical matrix-placement. When BOTH miss among directly-connected
// peers, a node asks an UPSTREAM peer "who has content_hash X?" — the shard
// analog of the DNS upstream fallback (`dns/resolver.rs` upstream hop).
//
// This is a LOCATE query (returns provider node_ids), NOT a data fetch
// (`TAG_SHARD_FETCH`, 0x02, transfers the shard bytes). Every peer is its
// own mini-tracker of its `ShardLocationIndex`, so the request is a single
// bounded, timeout-guarded upstream hop mirroring the shard-announce wire
// pattern (tag + count + fixed/length-prefixed payload).

/// Shard-locate request: `[TAG_SHARD_LOCATE][content_hash(32)]`. Asks the
/// receiving peer which providers it knows for `content_hash` (from its own
/// `ShardLocationIndex`, plus itself if it holds the shard locally).
pub(crate) const TAG_SHARD_LOCATE: u8 = 0x52;
/// Shard-locate response:
/// `[TAG_SHARD_LOCATE_RESPONSE][count(4 LE)][node_id_len(2 LE) + node_id_utf8]...`.
/// Provider node_ids the responding peer knows for the queried content hash.
/// Documented here alongside the request tag for the full wire protocol; the
/// authoritative codec + this constant live in `network::swarm_provider`, so the
/// dispatch layer only matches the request tag (responses are read by the caller).
#[allow(dead_code)]
pub(crate) const TAG_SHARD_LOCATE_RESPONSE: u8 = 0x53;

// ── S3.4: mirror attestation submission ──────────────────────────────
//
// S3.3 built the attestation type, its verification, the off-spine pool
// and the owner's seal — but nothing carried an attestation from the
// mirror that produced it to the owner that seals it. This is that hop.
//
// One-way and fire-and-forget, exactly like `TAG_SHARD_ANNOUNCE`: a
// mirror states "I hold and validated asset A at matrix cell C as of
// spine point P". There is no response tag, because acceptance is not a
// negotiation — the receiver verifies the FALCON envelope and records
// it, or does not.
//
// Wire payload and codec: `network::attestation_wire`.

/// Mirror attestation submission:
/// `[TAG_MIRROR_ATTEST][len(4 LE)][MirrorAttestation JSON]`.
pub(crate) const TAG_MIRROR_ATTEST: u8 = crate::network::attestation_wire::MIRROR_ATTEST_TAG;

// ── D3: presented asset-chain submission ─────────────────────────────
//
// D2 produced the unified `accept_asset_chain` receive operation but gave
// it no network ingress — only tests reached it. This is that ingress: a
// peer presents an asset's verified sub-chain (entries, never a `Block`),
// and the node runs it through `accept_asset_chain`'s full internal
// verification. The tag sits adjacent to `TAG_MIRROR_ATTEST` (0x54)
// because the two are the halves of the per-asset receive story.
//
// One-way and fire-and-forget, like `TAG_MIRROR_ATTEST`: there is no
// response tag, because adoption is not a negotiation — the receiver
// verifies lineage + every signer's FALCON envelope + the bounds, and
// files it off-spine, or does not.
//
// Wire payload and codec: `network::asset_chain_wire`.

/// Presented asset-chain submission:
/// `[TAG_ASSET_CHAIN][len(4 LE)][PresentedAssetChain JSON]`.
pub(crate) const TAG_ASSET_CHAIN: u8 = crate::network::asset_chain_wire::ASSET_CHAIN_TAG;

/// A request for the key of a shared asset, answered on the same stream.
pub(crate) const TAG_KEY_REQUEST: u8 = crate::network::asset_keys::KEY_REQUEST_TAG;
pub(crate) const TAG_CERTIFICATE: u8 = crate::network::certificates::CERTIFICATE_TAG;
pub(crate) const TAG_PAYMENT: u8 = crate::network::payments::PAYMENT_TAG;
pub(crate) const TAG_SHARD_QUESTION: u8 = crate::network::keeping::SHARD_QUESTION_TAG;
pub(crate) const TAG_CHAIN_QUESTION: u8 = crate::network::chain_question::CHAIN_QUESTION_TAG;
pub(crate) const TAG_PASSING_ON: u8 = crate::network::passing_on::PASSING_ON_TAG;
