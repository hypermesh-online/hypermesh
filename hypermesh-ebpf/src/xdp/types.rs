// Copyright (C) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! XDP types, configuration structs, and enums.
//!
//! Contains all public types for XDP management: `KernelPosConfig`,
//! `PacketDecision`, `FilterAction`, `XdpAttachMode`, `OffloadPolicy`,
//! `XdpStats`, `XdpFilterConfig`, and internal `AttachedProgram`.

use hypermesh_lib::MatrixPosition;

// -----------------------------------------------------------------------
// Kernel-side PoS configuration
// -----------------------------------------------------------------------

/// Configuration for kernel-side PoS structural validation.
///
/// Synced to the `pos_config_map` BPF array map (index 0).
///
/// These checks are non-cryptographic -- they reject obviously invalid
/// packets at wire speed (wrong algorithm byte, stale cache entries).
/// Full asymmetric crypto verification (FALCON-1024, Ed25519, ECDSA)
/// MUST remain in userspace because the BPF instruction set has no such
/// helpers.
///
/// There is deliberately **no difficulty setting**: PoWork is the hash of the
/// work done (a content-hash match), not a mining contest, so there is no
/// threshold for the kernel to enforce.
///
/// Serialization layout (24 bytes, little-endian, natural alignment — matches
/// C `struct pos_config`; u64 fields are 8-byte aligned):
///   `[0..8]`   max_timestamp_skew_ns (u64 LE)
///   `[8..16]`  validation_ttl_ns     (u64 LE)
///   `[16..20]` enabled               (u32 LE, 1 or 0)
///   `[20..24]` (padding)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelPosConfig {
    /// Maximum clock skew tolerance in nanoseconds (0 = disabled).
    /// Stored in the BPF map for future use; current kernel code
    /// uses `validation_ttl_ns` for staleness enforcement.
    pub max_timestamp_skew_ns: u64,
    /// How long a cached PoS validation is considered valid (ns).
    /// 0 means cached entries never expire (infinite TTL).
    pub validation_ttl_ns: u64,
    /// Whether kernel-side PoS structural checks are enabled.
    /// When false, the XDP program falls back to cache-only lookup.
    pub enabled: bool,
}

impl Default for KernelPosConfig {
    fn default() -> Self {
        Self {
            max_timestamp_skew_ns: 5 * 60 * 1_000_000_000, // 5 minutes
            validation_ttl_ns: 60 * 60 * 1_000_000_000,    // 1 hour
            enabled: true,
        }
    }
}

impl KernelPosConfig {
    /// Serialized size matching the C `struct pos_config` natural layout.
    pub const SIZE: usize = 24;

    /// Serialize to 24 bytes matching the C `struct pos_config` NATURAL
    /// (non-packed) layout — the u64 fields are 8-byte aligned, so the struct
    /// carries 4 trailing pad bytes.
    ///
    /// Layout (all little-endian; matches `struct pos_config` in hypermesh_xdp.c):
    ///   `[0..8]`   max_timestamp_skew_ns u64
    ///   `[8..16]`  validation_ttl_ns     u64
    ///   `[16..20]` enabled               u32
    ///   `[20..24]` (padding)
    pub fn to_bytes(&self) -> [u8; Self::SIZE] {
        let mut buf = [0u8; Self::SIZE];
        buf[0..8].copy_from_slice(&self.max_timestamp_skew_ns.to_le_bytes());
        buf[8..16].copy_from_slice(&self.validation_ttl_ns.to_le_bytes());
        buf[16..20].copy_from_slice(&(self.enabled as u32).to_le_bytes());
        buf
    }

    /// Deserialize from 24 bytes (C `struct pos_config` natural layout).
    ///
    /// Returns `None` if the slice is too short.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::SIZE {
            return None;
        }
        Some(Self {
            max_timestamp_skew_ns: u64::from_le_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]),
            validation_ttl_ns: u64::from_le_bytes([
                bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14],
                bytes[15],
            ]),
            enabled: u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) != 0,
        })
    }
}

// -----------------------------------------------------------------------
// Packet decision types (the three execution paths)
// -----------------------------------------------------------------------

/// Decision for an incoming packet. Represents the three HyperMesh execution paths:
/// 1. Pass (local execution)
/// 2. Redirect (zero-copy AF_XDP to STOQ)
/// 3. Forward (delegate to another matrix node)
/// 4. Drop (invalid)
#[derive(Debug, Clone, PartialEq)]
pub enum PacketDecision {
    /// XDP_PASS - deliver to local userspace for processing
    Pass,
    /// XDP_REDIRECT - zero-copy transfer to AF_XDP socket for STOQ
    Redirect { socket_index: u32 },
    /// XDP_TX / forward - delegate to another matrix node
    Forward { next_hop: MatrixPosition },
    /// XDP_DROP - packet is invalid, discard
    Drop { reason: String },
}

/// Legacy filter action (kept for backward compatibility with existing tests)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterAction {
    /// Pass packet to userspace
    Pass,
    /// Drop packet at kernel level
    Drop,
    /// Redirect to AF_XDP socket for zero-copy
    Redirect,
}

// -----------------------------------------------------------------------
// XDP attach mode and stats
// -----------------------------------------------------------------------

/// XDP attach mode
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum XdpAttachMode {
    /// Native mode (fastest, requires driver support)
    Native,
    /// Generic/SKB mode (slower, works everywhere)
    #[default]
    Generic,
    /// Offloaded to NIC hardware (if supported)
    Offload,
}

/// Policy for handling XDP hardware offload
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OffloadPolicy {
    /// Never attempt hardware offload (default)
    #[default]
    Disabled,
    /// Try hardware offload, fall back to native XDP if unavailable
    Opportunistic,
    /// Require hardware offload, fail if NIC doesn't support it
    Required,
}

/// XDP program statistics aggregated from kernel maps.
///
/// Byte-length telemetry is intentionally omitted: the kernel cannot see the
/// QUIC-encrypted payload, so a `bytes_processed` counter would always be zero
/// and misleading. Only packet-decision counters are surfaced.
#[derive(Debug, Default, Clone)]
pub struct XdpStats {
    pub packets_passed: u64,
    pub packets_dropped: u64,
    pub packets_redirected: u64,
}

/// XDP filter configuration
#[derive(Debug, Clone)]
pub struct XdpFilterConfig {
    /// Allow only QUIC packets (UDP port 9292)
    pub filter_quic_only: bool,
    /// Drop non-IPv6 packets
    pub drop_ipv4: bool,
    /// Maximum packet size to process
    pub max_packet_size: usize,
    /// Enable connection tracking in kernel map
    pub enable_connection_tracking: bool,
}

impl Default for XdpFilterConfig {
    fn default() -> Self {
        Self {
            filter_quic_only: true,
            drop_ipv4: true,
            max_packet_size: 65535,
            enable_connection_tracking: true,
        }
    }
}

// -----------------------------------------------------------------------
// Attached program tracking
// -----------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct XdpKernelAttachment {
    pub object_path: std::path::PathBuf,
    pub prog_name: String,
    pub prog_id: u32,
    pub prog_type: u32,
    pub prog_tag: String,
    pub interface: String,
    pub ifindex: u32,
    pub attach_mode: XdpAttachMode,
    pub map_ids: Vec<u32>,
}
#[derive(Default)]
pub(crate) struct AttachedProgram {
    pub _interface: String,
    pub _attach_mode: XdpAttachMode,
}

/// XDP action to take on packets (matches kernel XDP_* constants)
#[repr(u32)]
#[derive(Debug, Clone, Copy)]
pub enum XdpAction {
    /// Drop the packet
    Drop = 1,
    /// Pass packet to normal network stack
    Pass = 2,
    /// Redirect packet to AF_XDP socket
    Redirect = 3,
}

// -----------------------------------------------------------------------
// Binding gate ABI v1: mirrors programs/hm_binding.h, which is authoritative
// -----------------------------------------------------------------------

pub const HM_BINDING_ABI_VERSION: u32 = 1;
pub const HMESH_HDR_BINDING: u8 = 0x05;
pub const HM_MAP_BINDING: &str = "hm_binding_map";
pub const HM_MAP_BOOTSTRAP: &str = "hm_bootstrap";
pub const HM_MAP_STATS: &str = "hm_gate_stats";
/// `hm_gate_stats` indices; every gated packet increments exactly one.
pub const HM_CTR_EQUILIBRIUM: usize = 0;
pub const HM_CTR_BOOTSTRAP_ADMIT: usize = 1;
pub const HM_CTR_DEVIATION: usize = 2;
pub const HM_CTR_CONTEXT: usize = 3;
pub const HM_CTR_BOOTSTRAP_DENY: usize = 4;
pub const HM_CTR_MALFORMED: usize = 5;
pub const HM_CTR_COUNT: usize = 6;
/// Wire claim after its 4-byte header, map key, map value, bootstrap entry.
pub const HM_CLAIM_LEN: usize = 88;
pub const HM_KEY_LEN: usize = 72;
pub const HM_VALUE_LEN: usize = 16;
pub const HM_BOOTSTRAP_LEN: usize = 16;
/// Gate maps as the kernel must report them: (type, key, value, max_entries, flags), with
/// HASH 1, ARRAY 2, PERCPU_ARRAY 6 and BPF_F_RDONLY_PROG 0x80.
pub const HM_GATE_MAPS: [(&str, (u32, u32, u32, u32, u32)); 3] = [
    (HM_MAP_BINDING, (1, 72, 16, 4096, 0x80)),
    (HM_MAP_BOOTSTRAP, (2, 4, 16, 1, 0)),
    (HM_MAP_STATS, (6, 4, 8, 6, 0)),
];
/// Largest budget one explicit replenish may grant; every verified attach sets 0.
pub const MAX_BOOTSTRAP_GRANT: u64 = 64;
/// Authorization scope of a binding: session, commitment and direction, never an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BindingKey {
    pub session_id: [u8; 32],
    pub commitment: [u8; 32],
    pub direction: hypermesh_lib::authz::Direction,
}
/// A point (epoch, re, im): expected state y in the map, or claim x on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BindingState {
    pub epoch: u64,
    pub re: i32,
    pub im: i32,
}
/// Bootstrap budget and spend, and the gate counters summed over CPUs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GateAccounting {
    pub budget: u64,
    pub spent: u64,
    pub counters: [u64; HM_CTR_COUNT],
}
/// Why a binding operation left the kernel untouched.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EnforcementError {
    #[error("binding enforcement unsupported: built without kernel-attach")]
    Unsupported,
    #[error("binding enforcement absent: no verified XDP attachment")]
    NotAttached,
    /// Sticky until a fresh verified attach.
    #[error("binding enforcement lost: {0}")]
    Lost(String),
    #[error("binding request rejected: {0}")]
    Rejected(String),
}
