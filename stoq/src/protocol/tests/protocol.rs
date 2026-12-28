// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use crate::extensions::DefaultStoqExtensions;
use crate::protocol::frames;
use hypermesh_ebpf::{WireExtHeader, WIRE_HDR_MAGIC, WIRE_HDR_POS, WIRE_HDR_POS_ALG_FALCON};

#[test]
fn test_hypermesh_pos_prefix_matches_c_wire_layout() {
    // The emit side (apply_extensions / hypermesh_pos_prefix) must produce
    // the EXACT 44-byte on-wire sequence the C XDP program parses:
    //   [magic 0x484D BE][type 0x01][len 40] + hmesh_pos_header(40).
    // This is the load-bearing byte-identity contract.
    let extensions = Arc::new(DefaultStoqExtensions::new());
    let handler = StoqProtocolHandler::new(extensions.clone(), None, 1400);

    let data = b"hypermesh packet payload";
    let prefix = handler.hypermesh_pos_prefix(data);
    assert_eq!(
        prefix.len(),
        44,
        "4-byte common header + 40-byte PoS payload"
    );

    // Common header at offset 0: magic in network byte order (0x48 0x4D).
    assert_eq!(prefix[0], 0x48);
    assert_eq!(prefix[1], 0x4D);
    assert_eq!(u16::from_be_bytes([prefix[0], prefix[1]]), WIRE_HDR_MAGIC);
    assert_eq!(prefix[2], WIRE_HDR_POS);
    assert_eq!(prefix[3], 40);

    // PoS payload at offset 4: algorithm @0 (=FALCON), hash @8..40.
    assert_eq!(prefix[4], WIRE_HDR_POS_ALG_FALCON);
    // The carried work hash equals the packet's own BLAKE3 token hash.
    let token = extensions.tokenize_packet(data);
    assert_eq!(&prefix[12..44], &token.hash);

    // The common header parses back through the eBPF crate's C-offset reader.
    let common = WireExtHeader::from_bytes(&prefix[0..4]).expect("test: common header");
    assert_eq!(common.ext_type, WIRE_HDR_POS);
    assert_eq!(common.length, 40);
}

#[test]
fn test_apply_extensions_leads_with_hypermesh_header() {
    let extensions = Arc::new(DefaultStoqExtensions::new());
    let handler = StoqProtocolHandler::new(extensions.clone(), None, 1400);

    let data = b"lead frame is the hypermesh header";
    let frames = handler
        .apply_extensions(data)
        .expect("test: apply_extensions");
    assert!(!frames.is_empty());
    // The FIRST frame is the HyperMesh cleartext extension header.
    let lead = &frames[0];
    assert_eq!(u16::from_be_bytes([lead[0], lead[1]]), WIRE_HDR_MAGIC);
    assert_eq!(lead[2], WIRE_HDR_POS);
}

#[test]
fn test_token_frame_encoding() {
    let extensions = Arc::new(DefaultStoqExtensions::new());
    let handler = StoqProtocolHandler::new(extensions.clone(), None, 1400);

    let data = b"test data";
    let token = extensions.tokenize_packet(data);

    let encoded = handler
        .encode_token_frame(&token)
        .expect("test: expected success");
    assert!(!encoded.is_empty());

    // Decode the entire frame
    let decoded_frame = frames::StoqFrame::decode(encoded).expect("test: expected success");
    if let frames::StoqFrame::Token(decoded) = decoded_frame {
        assert_eq!(decoded.token.hash, token.hash);
        assert_eq!(decoded.token.sequence, token.sequence);
        assert_eq!(decoded.token.timestamp, token.timestamp);
    } else {
        panic!("Wrong frame type decoded");
    }
}

#[test]
fn test_shard_frame_encoding() {
    let extensions = Arc::new(DefaultStoqExtensions::new());
    let handler = StoqProtocolHandler::new(extensions.clone(), None, 10);

    let data = b"this is test data for sharding";
    let shards = extensions
        .shard_packet(data, 10)
        .expect("test: shard operation");

    for shard in shards {
        let encoded = handler
            .encode_shard_frame(&shard)
            .expect("test: shard operation");
        assert!(!encoded.is_empty());

        // Decode the entire frame
        let decoded_frame = frames::StoqFrame::decode(encoded).expect("test: expected success");
        if let frames::StoqFrame::Shard(decoded) = decoded_frame {
            assert_eq!(decoded.shard.shard_id, shard.shard_id);
            assert_eq!(decoded.shard.total_shards, shard.total_shards);
            assert_eq!(decoded.shard.sequence, shard.sequence);
            assert_eq!(decoded.shard.packet_hash, shard.packet_hash);
            assert_eq!(decoded.shard.data, shard.data);
        } else {
            panic!("Wrong frame type decoded");
        }
    }
}
