// Copyright (C) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
use crate::policy_maps::ValidationPolicy;

#[test]
fn binding_abi_matches_hm_binding_h() {
    let header = include_str!("../../../programs/hm_binding.h");
    let lines: Vec<String> = header
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    let quoted = |name: &str| format!("\"{name}\"");
    for (name, value) in [
        ("HM_BINDING_ABI_VERSION", HM_BINDING_ABI_VERSION.to_string()),
        ("HMESH_HDR_BINDING", format!("{HMESH_HDR_BINDING:#04x}")),
        ("HM_MAP_BINDING", quoted(HM_MAP_BINDING)),
        ("HM_MAP_BOOTSTRAP", quoted(HM_MAP_BOOTSTRAP)),
        ("HM_MAP_STATS", quoted(HM_MAP_STATS)),
        ("HM_CTR_EQUILIBRIUM", HM_CTR_EQUILIBRIUM.to_string()),
        ("HM_CTR_BOOTSTRAP_ADMIT", HM_CTR_BOOTSTRAP_ADMIT.to_string()),
        ("HM_CTR_DEVIATION", HM_CTR_DEVIATION.to_string()),
        ("HM_CTR_CONTEXT", HM_CTR_CONTEXT.to_string()),
        ("HM_CTR_BOOTSTRAP_DENY", HM_CTR_BOOTSTRAP_DENY.to_string()),
        ("HM_CTR_MALFORMED", HM_CTR_MALFORMED.to_string()),
        ("HM_CTR_COUNT", HM_CTR_COUNT.to_string()),
    ] {
        let define = format!("#define {name} {value}");
        let found = lines
            .iter()
            .any(|l| *l == define || l.starts_with(&format!("{define} ")));
        assert!(found, "{define}");
    }
    for fact in [
        format!("sizeof(struct hm_binding_claim) == {HM_CLAIM_LEN}"),
        format!("sizeof(struct hm_binding_key) == {HM_KEY_LEN}"),
        format!("sizeof(struct hm_binding_value) == {HM_VALUE_LEN}"),
        format!("sizeof(struct hm_bootstrap) == {HM_BOOTSTRAP_LEN}"),
        "__uint(max_entries, 4096); __uint(map_flags, BPF_F_RDONLY_PROG)".into(),
    ] {
        assert!(header.contains(&fact), "{fact}");
    }
    assert_eq!(HM_GATE_MAPS[0].1 .2 as usize, HM_VALUE_LEN);
}

/// Exact bytes of key, value and claim, each field at the offset hm_binding.h asserts.
#[test]
fn binding_bytes_sit_at_hm_binding_h_offsets() {
    let header = include_str!("../../../programs/hm_binding.h");
    let at = |s: &str, field: &str, off: usize| {
        let fact = format!("HM_OFF({s}, {field}) == {off}");
        assert!(header.contains(&fact), "{fact}");
        off
    };
    let key = BindingKey {
        session_id: [0x11; 32],
        commitment: [0x22; 32],
        direction: hypermesh_lib::authz::Direction::ResponderToInitiator,
    };
    let (epoch, re, im) = (0x0102_0304_0506_0708u64, -3i32, -0x0A0B_0C0Di32);
    let y = BindingState { epoch, re, im };
    let mut want_key = [0u8; HM_KEY_LEN]; // reserved stays zero
    want_key[..32].fill(0x11);
    want_key[at("hm_binding_key", "commitment", 32)..64].fill(0x22);
    let d = at("hm_binding_key", "direction", 64);
    want_key[d..d + 4].copy_from_slice(&2u32.to_ne_bytes());
    assert_eq!(key.to_map_bytes(), want_key);
    let mut want_y = [0u8; HM_VALUE_LEN];
    want_y[..8].copy_from_slice(&epoch.to_ne_bytes());
    want_y[at("hm_binding_value", "re", 8)..12].copy_from_slice(&re.to_ne_bytes());
    want_y[at("hm_binding_value", "im", 12)..16].copy_from_slice(&im.to_ne_bytes());
    let deadline = 0x1112_1314_1516_1718u64;
    want_y[at("hm_binding_value", "deadline", 16)..].copy_from_slice(&deadline.to_ne_bytes());
    assert_eq!(y.to_map_bytes(deadline), want_y);
    let c = |field: &str, off: usize| 4 + at("hm_binding_claim", field, off);
    let mut want = [0u8; 4 + HM_CLAIM_LEN]; // reserved[6] stays zero
    want[..4].copy_from_slice(&[0x48, 0x4D, 0x05, 88]);
    want[4..36].fill(0x11);
    want[36..68].fill(0x22);
    want[c("epoch", 64)..][..8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    want[c("re", 72)..][..4].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFD]);
    want[c("im", 76)..][..4].copy_from_slice(&[0xF5, 0xF4, 0xF3, 0xF3]);
    want[c("direction", 80)] = 2;
    want[c("sigma", 81)] = 0xFF; // sign(im) = -1
    assert_eq!(y.to_claim(&key), want);
}

// These byte-level tests verify the userspace map-population wire
// format matches the C structs in `hypermesh_xdp.c` EXACTLY. They do
// not require a running kernel — the kernel DROP == allowlist-reject
// behaviour is verified separately on the remote (P8).

#[test]
fn asset_hash_entry_layout_matches_c_struct() {
    // C: __u8 expected_hash[32]; __u32 shard_count; __u8 registered;
    // padded to 40 bytes.
    let hash = [0x11u8; 32];
    let bytes = asset_hash_entry_to_bytes(&hash, 14, true);
    assert_eq!(bytes.len(), 40);
    assert_eq!(&bytes[0..32], &hash);
    assert_eq!(
        u32::from_le_bytes([bytes[32], bytes[33], bytes[34], bytes[35]]),
        14
    );
    assert_eq!(bytes[36], 1); // registered
    assert_eq!(&bytes[37..40], &[0u8; 3]); // padding
}

#[test]
fn asset_hash_entry_unregistered() {
    let bytes = asset_hash_entry_to_bytes(&[0u8; 32], 0, false);
    assert_eq!(bytes[36], 0);
}

#[test]
fn pos_validation_layout_matches_c_struct() {
    // C: __u8 algorithm; __u32 reserved; __u8 validated;
    // __u64 last_validated; (natural alignment -> 24 bytes)
    let bytes = pos_validation_to_bytes(0x01, true, 0xDEAD_BEEF_u64);
    assert_eq!(bytes.len(), 24);
    assert_eq!(bytes[0], 0x01); // algorithm = FALCON
                                // `reserved` @4..8 is always zero — no difficulty is carried.
    assert_eq!(
        u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        0
    );
    assert_eq!(bytes[8], 1); // validated
    let ts = u64::from_le_bytes([
        bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22], bytes[23],
    ]);
    assert_eq!(ts, 0xDEAD_BEEF);
}

#[test]
fn pos_validation_not_validated() {
    let bytes = pos_validation_to_bytes(0x01, false, 0);
    assert_eq!(bytes[8], 0);
}

#[test]
fn policy_value_is_16_bytes_four_u32() {
    // Mirrors the kernel `struct policy_value` (4x u32).
    let strict = policy_to_bytes(&ValidationPolicy::strict());
    assert_eq!(strict.len(), 16);
    // strict => requires_pos=1, validate_asset_hash=1,
    // check_matrix_routing=1, privacy_tier=2.
    assert_eq!(
        u32::from_le_bytes([strict[0], strict[1], strict[2], strict[3]]),
        1
    );
    assert_eq!(
        u32::from_le_bytes([strict[12], strict[13], strict[14], strict[15]]),
        2
    );
}
