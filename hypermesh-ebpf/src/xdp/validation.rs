// Copyright (C) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! XDP packet validation: userspace validation path, header checks, and the
//! kernel-map serializers for the XDP allowlist datapath.
//!
//! The userspace EXT_* packet parser (`validate_packet` and the per-header
//! `validate_*` helpers) is the documented §5.4 userspace pre-validation path.
//! It is LIVE again under A4-CORRECT because STOQ now emits the plaintext
//! HyperMesh extension header on the send path (`apply_extensions`) — it was
//! only ever "dead" because nothing emitted the header it parses. With
//! `kernel-attach`, the XDP program handles classification in-kernel; this path
//! is the userspace fallback / deep-validation companion.
//!
//! The serializer functions (`policy_to_bytes`, `pos_validation_to_bytes`,
//! `asset_hash_entry_to_bytes`) encode userspace state into the exact wire
//! layout the kernel XDP program's BPF maps expect, and are consumed by
//! `manager.rs` under the `kernel-attach` feature.

use crate::hypermesh_headers::*;
use crate::validation::FastValidationResult;

use super::manager::XdpManager;
use super::types::*;

// -----------------------------------------------------------------------
// Packet validation (userspace path)
// -----------------------------------------------------------------------

impl XdpManager {
    /// Validate a packet and return a decision (the three execution paths).
    ///
    /// This is the userspace validation path. With kernel-attach, the XDP
    /// program handles this at kernel level; this function serves as fallback
    /// and as the deep-validation companion to the kernel fast path.
    ///
    /// Enforces all policy flags:
    /// - `max_packet_size`: Drop oversized packets
    /// - `requires_pos`: Parse and validate PoS header from packet
    /// - `validate_asset_hash`: Check asset hash header in packet
    /// - `check_matrix_routing`: Verify matrix routing header in packet
    pub fn validate_packet(&self, connection_id: u64, packet_data: &[u8]) -> PacketDecision {
        let policy = self.policy_manager.get_policy(connection_id);

        // Check packet size
        if packet_data.len() > policy.max_packet_size as usize {
            return PacketDecision::Drop {
                reason: format!(
                    "Packet too large: {} > {}",
                    packet_data.len(),
                    policy.max_packet_size
                ),
            };
        }

        // Enforce PoS validation when required by policy
        if policy.requires_pos {
            if packet_data.len() < ProofOfStateHeader::SIZE {
                return PacketDecision::Drop {
                    reason: format!(
                        "Packet too short for PoS header: {} < {}",
                        packet_data.len(),
                        ProofOfStateHeader::SIZE
                    ),
                };
            }

            match ProofOfStateHeader::from_bytes(packet_data) {
                Some(header) => {
                    let result = self.pos_validator.validate_fast(&header);
                    if !result.all_ok() {
                        return PacketDecision::Drop {
                            reason: format!(
                                "PoS validation failed: timestamp={}, stake={}, work={}, space={}",
                                result.timestamp_ok,
                                result.stake_ok,
                                result.work_ok,
                                result.space_ok
                            ),
                        };
                    }
                }
                None => {
                    return PacketDecision::Drop {
                        reason: "Failed to parse PoS header".to_string(),
                    };
                }
            }
        }

        // Enforce asset hash validation when required by policy
        if policy.validate_asset_hash {
            // Asset hash header follows PoS header (or starts at offset 0
            // if PoS is not required).
            let offset = if policy.requires_pos {
                ProofOfStateHeader::SIZE
            } else {
                0
            };

            if packet_data.len() < offset + AssetHashHeader::SIZE {
                return PacketDecision::Drop {
                    reason: format!(
                        "Packet too short for asset hash header at offset {}: {} < {}",
                        offset,
                        packet_data.len(),
                        offset + AssetHashHeader::SIZE
                    ),
                };
            }

            match AssetHashHeader::from_bytes(&packet_data[offset..]) {
                Some(header) => {
                    if !header.validate_shard_indices() {
                        return PacketDecision::Drop {
                            reason: format!(
                                "Invalid shard indices: {}/{}",
                                header.shard_index, header.shard_count
                            ),
                        };
                    }
                }
                None => {
                    return PacketDecision::Drop {
                        reason: "Failed to parse asset hash header".to_string(),
                    };
                }
            }
        }

        // Enforce matrix routing validation when required by policy
        if policy.check_matrix_routing {
            // Routing header follows PoS + asset hash headers
            let mut offset = 0;
            if policy.requires_pos {
                offset += ProofOfStateHeader::SIZE;
            }
            if policy.validate_asset_hash {
                offset += AssetHashHeader::SIZE;
            }

            if packet_data.len() < offset + MatrixRoutingHeader::MIN_SIZE {
                return PacketDecision::Drop {
                    reason: format!(
                        "Packet too short for routing header at offset {}: {} < {}",
                        offset,
                        packet_data.len(),
                        offset + MatrixRoutingHeader::MIN_SIZE
                    ),
                };
            }

            match MatrixRoutingHeader::from_bytes(&packet_data[offset..]) {
                Some(routing) => {
                    // Use u16::MAX as matrix size bound (permissive)
                    if !routing.validate_path(u16::MAX) {
                        return PacketDecision::Drop {
                            reason: "Matrix routing path validation failed".to_string(),
                        };
                    }
                }
                None => {
                    return PacketDecision::Drop {
                        reason: "Failed to parse matrix routing header".to_string(),
                    };
                }
            }
        }

        // Default: pass to userspace for processing
        PacketDecision::Pass
    }

    /// Validate a packet returning legacy FilterAction for backward compatibility
    pub fn validate_packet_userspace(
        &self,
        connection_id: u64,
        packet_data: &[u8],
    ) -> FilterAction {
        match self.validate_packet(connection_id, packet_data) {
            PacketDecision::Pass => FilterAction::Pass,
            PacketDecision::Redirect { .. } => FilterAction::Redirect,
            PacketDecision::Forward { .. } => FilterAction::Pass,
            PacketDecision::Drop { .. } => FilterAction::Drop,
        }
    }

    /// Validate Proof of State extension header using the enhanced four-proof
    /// validator. Returns true only if all four proofs pass fast validation.
    pub fn validate_proof_of_state(&self, proof: &ProofOfStateHeader) -> bool {
        let result = self.pos_validator.validate_fast(proof);
        if !result.all_ok() {
            tracing::warn!(
                "Proof of State fast validation failed: timestamp={}, stake={}, work={}, space={}",
                result.timestamp_ok,
                result.stake_ok,
                result.work_ok,
                result.space_ok
            );
            return false;
        }
        true
    }

    /// Validate Proof of State with detailed per-proof results.
    pub fn validate_proof_of_state_detailed(
        &self,
        proof: &ProofOfStateHeader,
    ) -> FastValidationResult {
        self.pos_validator.validate_fast(proof)
    }

    /// Validate Asset Hash extension header
    pub fn validate_asset_hash(&self, header: &AssetHashHeader, _payload: &[u8]) -> bool {
        if !header.validate_shard_indices() {
            tracing::warn!("Invalid shard indices in asset hash header");
            return false;
        }
        true
    }

    /// Validate Matrix Routing extension header
    pub fn validate_matrix_routing(&self, routing: &MatrixRoutingHeader, matrix_size: u16) -> bool {
        if !routing.validate_path(matrix_size) {
            tracing::warn!("Invalid matrix routing path");
            return false;
        }
        true
    }
}

/// Serialize a `ValidationPolicy` to the 16-byte `struct policy_value`
/// wire format the kernel XDP program expects (all fields `u32` LE).
///
/// This MUST match the C `struct policy_value` in `hypermesh_xdp.c`:
/// ```c
/// struct policy_value {
///     __u32 requires_pos;
///     __u32 validate_asset_hash;
///     __u32 check_matrix_routing;
///     __u32 privacy_tier;
/// };
/// ```
/// Layout (16 bytes, little-endian):
///   `[0..4]`   requires_pos         (bool as 0/1)
///   `[4..8]`   validate_asset_hash  (bool as 0/1)
///   `[8..12]`  check_matrix_routing (bool as 0/1)
///   `[12..16]` privacy_tier         (u8 zero-extended)
///
/// `max_packet_size` / `rate_limit_per_sec` are userspace-only fields (the
/// kernel policy struct does not carry them).
#[cfg(any(feature = "kernel-attach", test))]
pub(crate) fn policy_to_bytes(policy: &crate::policy_maps::ValidationPolicy) -> [u8; 16] {
    let mut buf = [0u8; 16];
    buf[0..4].copy_from_slice(&(policy.requires_pos as u32).to_le_bytes());
    buf[4..8].copy_from_slice(&(policy.validate_asset_hash as u32).to_le_bytes());
    buf[8..12].copy_from_slice(&(policy.check_matrix_routing as u32).to_le_bytes());
    buf[12..16].copy_from_slice(&u32::from(policy.privacy_tier).to_le_bytes());
    buf
}

/// Serialize an asset-hash registry entry to the 40-byte
/// `struct asset_hash_entry` wire format the kernel expects.
///
/// Matches the C struct in `hypermesh_xdp.c`:
/// ```c
/// struct asset_hash_entry {
///     __u8  expected_hash[32];
///     __u32 shard_count;
///     __u8  registered;   /* padded to 4-byte alignment -> 40 bytes total */
/// };
/// ```
/// Layout (40 bytes, little-endian):
///   `[0..32]`  expected_hash (BLAKE3, 32 bytes)
///   `[32..36]` shard_count   (u32 LE)
///   `[36]`     registered    (1 = registered on blockchain)
///   `[37..40]` padding
#[cfg(any(feature = "kernel-attach", test))]
pub(crate) fn asset_hash_entry_to_bytes(
    expected_hash: &[u8; 32],
    shard_count: u32,
    registered: bool,
) -> [u8; 40] {
    let mut buf = [0u8; 40];
    buf[0..32].copy_from_slice(expected_hash);
    buf[32..36].copy_from_slice(&shard_count.to_le_bytes());
    buf[36] = registered as u8;
    buf
}

/// Serialize a PoS validation cache entry to the 24-byte
/// `struct pos_validation` wire format the kernel expects.
///
/// Matches the C struct in `hypermesh_xdp.c`:
/// ```c
/// struct pos_validation {
///     __u8  algorithm;
///     __u32 reserved;         /* must be zero */
///     __u8  validated;
///     __u64 last_validated;   /* 8-byte aligned -> 24 bytes total */
/// };
/// ```
/// Layout (24 bytes, little-endian, natural C alignment):
///   `[0]`      algorithm      (0x01 FALCON / 0x02 Ed25519 / 0x03 ECDSA)
///   `[1..4]`   padding
///   `[4..8]`   reserved       (u32 LE, always zero)
///   `[8]`      validated      (1 = passed cryptographic verification)
///   `[9..16]`  padding
///   `[16..24]` last_validated (u64 LE, bpf_ktime_get_ns() at write time)
///
/// `reserved` formerly carried a PoW difficulty target. PoWork is a
/// content-hash match, not a mining contest, so the word is now always zero
/// and exists only to keep `last_validated` 8-byte aligned.
#[cfg(any(feature = "kernel-attach", test))]
pub(crate) fn pos_validation_to_bytes(
    algorithm: u8,
    validated: bool,
    last_validated_ns: u64,
) -> [u8; 24] {
    let mut buf = [0u8; 24];
    buf[0] = algorithm;
    // buf[4..8] `reserved` stays zero.
    buf[8] = validated as u8;
    buf[16..24].copy_from_slice(&last_validated_ns.to_le_bytes());
    buf
}

impl BindingKey {
    /// `struct hm_binding_key`, host order. The direction type admits only codes 1 and 2 and
    /// `reserved` is always zero, so no key the gate cannot reach is ever written.
    pub fn to_map_bytes(&self) -> [u8; HM_KEY_LEN] {
        let mut buf = [0u8; HM_KEY_LEN];
        buf[..32].copy_from_slice(&self.session_id);
        buf[32..64].copy_from_slice(&self.commitment);
        buf[64..68].copy_from_slice(&u32::from(self.direction.code()).to_ne_bytes());
        buf
    }
}

impl BindingState {
    /// `struct hm_binding_value`, host order: authorizes while CLOCK_MONOTONIC < `deadline_ns`.
    pub fn to_map_bytes(&self, deadline_ns: u64) -> [u8; HM_VALUE_LEN] {
        let mut buf = [0u8; HM_VALUE_LEN];
        buf[..8].copy_from_slice(&self.epoch.to_ne_bytes());
        buf[8..12].copy_from_slice(&self.re.to_ne_bytes());
        buf[12..16].copy_from_slice(&self.im.to_ne_bytes());
        buf[16..].copy_from_slice(&deadline_ns.to_ne_bytes());
        buf
    }

    /// This point claimed on `key`: magic 0x484D, type, length 88, then
    /// `struct hm_binding_claim` in network order with sigma = sign(im).
    pub fn to_claim(&self, key: &BindingKey) -> [u8; 4 + HM_CLAIM_LEN] {
        let mut buf = [0u8; 4 + HM_CLAIM_LEN];
        buf[..4].copy_from_slice(&[0x48, 0x4D, HMESH_HDR_BINDING, HM_CLAIM_LEN as u8]);
        buf[4..68].copy_from_slice(&key.to_map_bytes()[..64]);
        buf[68..76].copy_from_slice(&self.epoch.to_be_bytes());
        buf[76..80].copy_from_slice(&self.re.to_be_bytes());
        buf[80..84].copy_from_slice(&self.im.to_be_bytes());
        buf[84..86].copy_from_slice(&[key.direction.code(), self.im.signum() as u8]);
        buf
    }
}

/// `struct hm_bootstrap` {budget, spent}, host order.
#[cfg(feature = "kernel-attach")]
pub(crate) fn bootstrap_to_bytes(budget: u64, spent: u64) -> [u8; HM_BOOTSTRAP_LEN] {
    let mut buf = [0u8; HM_BOOTSTRAP_LEN];
    buf[..8].copy_from_slice(&budget.to_ne_bytes());
    buf[8..].copy_from_slice(&spent.to_ne_bytes());
    buf
}

#[cfg(test)]
mod map_serializer_tests {
    use super::*;
    use crate::policy_maps::ValidationPolicy;

    #[test]
    fn binding_abi_matches_hm_binding_h() {
        let header = include_str!("../../programs/hm_binding.h");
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
        let header = include_str!("../../programs/hm_binding.h");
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
}
