// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;

fn hash(seed: u8) -> ContentHash {
    ContentHash([seed; 32])
}

// -- A2 shard-locate codec tests ---------------------------------------

#[test]
fn test_shard_locate_request_roundtrip() {
    let ch = hash(0x9A);
    let req = build_shard_locate_request(&ch);
    assert_eq!(req.len(), 33);
    assert_eq!(req[0], TAG_SHARD_LOCATE);
    assert_eq!(parse_shard_locate_request(&req), Some(ch));
}

#[test]
fn test_shard_locate_request_rejects_malformed() {
    // Too short.
    assert_eq!(parse_shard_locate_request(&[TAG_SHARD_LOCATE, 0x01]), None);
    // Wrong tag.
    let mut wrong = build_shard_locate_request(&hash(0x01));
    wrong[0] = 0xFF;
    assert_eq!(parse_shard_locate_request(&wrong), None);
}

#[test]
fn test_shard_locate_response_roundtrip() {
    let ids = vec!["9f4fc6ed4ba7".to_string(), "deadbeefcafe0011".to_string()];
    let resp = build_shard_locate_response(&ids);
    assert_eq!(resp[0], TAG_SHARD_LOCATE_RESPONSE);
    let parsed = parse_shard_locate_response(&resp);
    assert_eq!(parsed, ids);
}

#[test]
fn test_shard_locate_response_empty() {
    let resp = build_shard_locate_response(&[]);
    assert_eq!(resp.len(), 5);
    assert!(parse_shard_locate_response(&resp).is_empty());
}

#[test]
fn test_shard_locate_response_truncated_is_lenient() {
    // A count claiming 2 ids but with the second truncated yields only
    // the intact first id (garbled upstream answer == fewer providers).
    let mut resp = build_shard_locate_response(&["abc".to_string()]);
    // Bump count to 2 without adding the second id.
    resp[1] = 2;
    let parsed = parse_shard_locate_response(&resp);
    assert_eq!(parsed, vec!["abc".to_string()]);
}

#[test]
fn test_shard_locate_response_rejects_oversized_count_no_alloc() {
    // A malicious upstream answers with a 5-byte response claiming u32::MAX
    // providers. `count` must be capped to what the buffer can hold so we do
    // NOT pre-allocate ~103 GB (a remote SIGABRT). Empty buffer → 0 count.
    let resp = [TAG_SHARD_LOCATE_RESPONSE, 0xFF, 0xFF, 0xFF, 0xFF];
    let parsed = parse_shard_locate_response(&resp);
    assert!(parsed.is_empty());
}
