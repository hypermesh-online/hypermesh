// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

// ── A6.6: enveloped SHARD_FETCH response framing + parse ─────────────

fn sample_registration(shard_id: [u8; 32]) -> BlockAssetEntry {
    use crate::assets::core::AssetRegistration;
    use crate::blockchain::block::StoragePointer;
    use crate::matrix::coordinate::MatrixCoordinate;
    use trustchain::proof_of_state::StateProof;

    let coord = MatrixCoordinate::new(3, 3, 3).expect("test: coord");
    let reg = AssetRegistration::genesis(coord);
    let asset_hash = *blake3::hash(reg.to_string().as_bytes()).as_bytes();
    BlockAssetEntry::new_bound(
        asset_hash,
        &StateProof::new_for_testing(),
        StoragePointer::Sharded {
            shard_hashes: vec![shard_id],
            placements: vec![coord],
        },
        reg,
    )
}

/// Round-trip: an enveloped response with a registration parses back to the
/// exact shard bytes + the exact registration entry.
#[test]
fn parse_recovers_enveloped_shard_and_registration() {
    let shard_data: Vec<u8> = (0..777).map(|i| (i % 256) as u8).collect();
    let shard_id = ContentHash(*blake3::hash(&shard_data).as_bytes());
    let entry = sample_registration(shard_id.0);
    let reg_json = serde_json::to_vec(&entry).expect("test: serialize entry");

    let framed = frame_shard_response(&shard_data, &reg_json);
    let (got_shard, got_reg) = parse_shard_response(&framed, &shard_id);

    assert_eq!(got_shard, shard_data, "shard bytes must round-trip");
    assert_eq!(
        got_reg.expect("test: registration recovered"),
        entry,
        "registration entry must round-trip exactly",
    );
}

/// An enveloped response with NO registration (empty trailing segment)
/// parses to the shard and `None`.
#[test]
fn parse_recovers_enveloped_shard_without_registration() {
    let shard_data = vec![0xAB; 300];
    let shard_id = ContentHash(*blake3::hash(&shard_data).as_bytes());

    let framed = frame_shard_response(&shard_data, &[]);
    let (got_shard, got_reg) = parse_shard_response(&framed, &shard_id);

    assert_eq!(got_shard, shard_data);
    assert!(got_reg.is_none(), "no trailing bytes → no registration");
}

/// BACKWARDS-COMPAT: a BARE response (old server, no length prefix) is
/// treated as raw shard bytes with no registration — the content-address
/// gate disambiguates it from the enveloped shape.
#[test]
fn parse_falls_back_to_bare_response() {
    // Bare shard bytes: exactly what the legacy `handle_incoming_shard_stream`
    // serve path sends (`stream.send(&shard_data)`).
    let shard_data = vec![0xCD; 64];
    let shard_id = ContentHash(*blake3::hash(&shard_data).as_bytes());

    let (got_shard, got_reg) = parse_shard_response(&shard_data, &shard_id);

    assert_eq!(got_shard, shard_data, "bare bytes returned as the shard");
    assert!(got_reg.is_none(), "bare response carries no registration");
}

/// A bare response whose leading 4 bytes HAPPEN to look like a length prefix
/// still falls back to bare, because the framed-shard content-address gate
/// fails (the framed slice does not hash to the requested id).
#[test]
fn parse_bare_response_with_prefixlike_bytes_falls_back() {
    // 40 bytes; the first 4 read as a large BE length (0x01020304) that is
    // NOT <= remaining, so the envelope branch is skipped and we fall back.
    let mut shard_data = vec![0x01u8, 0x02, 0x03, 0x04];
    shard_data.extend_from_slice(&[0x55u8; 36]);
    let shard_id = ContentHash(*blake3::hash(&shard_data).as_bytes());

    let (got_shard, got_reg) = parse_shard_response(&shard_data, &shard_id);
    assert_eq!(got_shard, shard_data);
    assert!(got_reg.is_none());
}

/// An empty response (shard not found) yields empty bytes + no registration.
#[test]
fn parse_empty_response_is_not_found() {
    let shard_id = ContentHash([0x11u8; 32]);
    let (got_shard, got_reg) = parse_shard_response(&[], &shard_id);
    assert!(got_shard.is_empty());
    assert!(got_reg.is_none());
}

/// The enveloped serve path (`build_enveloped_response`) with a blockchain
/// that HAS the registration produces bytes the client parses back to the
/// registration; with `None` blockchain it produces a registration-less
/// envelope. End-to-end frame↔parse symmetry across the serve+fetch split.
#[tokio::test]
async fn serve_envelope_round_trips_through_parse() {
    use crate::blockchain::node_chain::NodeBlockchain;
    use crate::matrix::coordinate::MatrixCoordinate;

    let coord = MatrixCoordinate::new(4, 4, 4).expect("test: coord");
    let chain = NodeBlockchain::new(coord);

    // Register a sharded asset on the chain so registration_for_shard hits.
    let shard_data = vec![0x7Au8; 200];
    let shard_id = ContentHash(*blake3::hash(&shard_data).as_bytes());
    let entry = sample_registration(shard_id.0);
    // new_for_testing proof passes add_block's validate().
    chain
        .add_block(vec![entry.clone()])
        .await
        .expect("test: register sharded asset");

    // Serve WITH chain → envelope carries the registration.
    let served = build_enveloped_response(&shard_id, &shard_data, Some(&chain)).await;
    let (got_shard, got_reg) = parse_shard_response(&served, &shard_id);
    assert_eq!(got_shard, shard_data);
    assert!(
        got_reg.is_some(),
        "serve-with-chain must attach a registration"
    );

    // Serve WITHOUT chain → registration-less envelope.
    let served_none = build_enveloped_response(&shard_id, &shard_data, None).await;
    let (got_shard2, got_reg2) = parse_shard_response(&served_none, &shard_id);
    assert_eq!(got_shard2, shard_data);
    assert!(
        got_reg2.is_none(),
        "serve-without-chain carries no registration"
    );
}
