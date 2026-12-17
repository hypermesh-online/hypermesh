// Copyright (C) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! XDP manager: program attachment, kernel map operations, and lifecycle.
//!
//! Packet validation methods are in `validation.rs`.

use anyhow::{anyhow, Result};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use crate::capabilities::NicCapabilities;
use crate::policy_maps::PolicyManager;
use crate::validation::ProofOfStateValidator;

#[cfg(feature = "kernel-attach")]
use super::validation::{asset_hash_entry_to_bytes, policy_to_bytes, pos_validation_to_bytes};

use super::types::*;

/// Read CLOCK_MONOTONIC in nanoseconds via `clock_gettime`, sharing the
/// exact kernel clock base used by `bpf_ktime_get_ns()`. This makes the
/// XDP program's `now - last_validated > ttl` TTL comparison meaningful
/// across the userspace/kernel boundary (a process-relative `Instant`
/// would NOT share the kernel base and would corrupt the TTL math).
/// Binding deadlines use it too. A failed read is an error, never a zero.
#[cfg(feature = "kernel-attach")]
fn monotonic_now_ns() -> Result<u64> {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid, fully-owned timespec; clock_gettime only
    // writes into it and returns 0 on success.
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok((ts.tv_sec as u64)
        .saturating_mul(1_000_000_000)
        .saturating_add(ts.tv_nsec as u64))
}

// -----------------------------------------------------------------------
// Unified XDP Manager
// -----------------------------------------------------------------------

/// Unified XDP manager for the HyperMesh eBPF subsystem.
///
/// Combines XDP program attachment/detachment with HyperMesh-specific
/// packet validation (PoS headers, asset hashes, matrix routing).
pub struct XdpManager {
    /// Attached interfaces and their programs
    pub(super) attached: Arc<RwLock<HashMap<String, AttachedProgram>>>,
    /// Per-interface XDP statistics
    stats: Arc<RwLock<XdpStats>>,
    /// Whether XDP kernel support is detected
    available: bool,
    /// Policy manager for validation decisions
    pub(super) policy_manager: PolicyManager,
    /// Structural four-proof pre-validator for the userspace PoS path.
    ///
    /// Used by the packet-validation methods in `validation.rs` (the
    /// documented §5.4 userspace pre-validation). Kernel-attach does the
    /// same structural checks in-kernel; this drives the userspace fallback
    /// and the deep-validation companion.
    pub(super) pos_validator: ProofOfStateValidator,
    /// Hardware offload policy
    pub(crate) offload_policy: OffloadPolicy,
    /// Loaded BPF handle (only present when kernel-attach feature enabled).
    ///
    /// Held behind an `Arc<Mutex<..>>` so per-event map writes
    /// (`update_asset_hash_map`, `update_pos_header_map`, …) can take
    /// `&self` — the orchestrator drives them through a shared `&self`
    /// config API and a `RwLock` read guard, so `&mut self` is not
    /// available at the point of the kernel write.
    #[cfg(feature = "kernel-attach")]
    bpf: Arc<parking_lot::Mutex<Option<aya::Bpf>>>,
    pub(crate) kernel_attachment: Arc<RwLock<Option<XdpKernelAttachment>>>,
    gate: Arc<BindingGate>,
}

impl XdpManager {
    pub const DEFAULT_OBJECT_PATHS: [&str; 3] = [
        "/sys/fs/bpf/hypermesh_xdp",
        "target/bpf/hypermesh_xdp.o",
        "target/bpf/stoq_xdp.o",
    ];
    pub fn default_object_paths() -> &'static [&'static str] {
        &Self::DEFAULT_OBJECT_PATHS
    }
    /// Create a new XDP manager
    pub fn new(policy_manager: PolicyManager) -> Result<Self> {
        let available = Self::check_xdp_support();

        if available {
            tracing::info!("XDP support detected on this system");
        } else {
            tracing::debug!("XDP not available, userspace validation active");
        }

        Ok(Self {
            attached: Arc::new(RwLock::new(HashMap::new())),
            stats: Arc::new(RwLock::new(XdpStats::default())),
            available,
            policy_manager,
            pos_validator: ProofOfStateValidator::default(),
            offload_policy: OffloadPolicy::Disabled,
            #[cfg(feature = "kernel-attach")]
            bpf: Arc::new(parking_lot::Mutex::new(None)),
            kernel_attachment: Arc::new(RwLock::new(None)),
            gate: Arc::default(),
        })
    }

    fn check_xdp_support() -> bool {
        #[cfg(target_os = "linux")]
        {
            std::path::Path::new("/sys/fs/bpf").exists()
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }

    /// Whether XDP kernel attachment is available
    pub fn is_available(&self) -> bool {
        self.available
    }

    // -------------------------------------------------------------------
    // XDP program attachment
    // -------------------------------------------------------------------

    /// Attach the HyperMesh XDP program to a network interface.
    ///
    /// With `kernel-attach` feature: loads the unified `hypermesh_xdp` program
    /// into the kernel and attaches to the interface via aya.
    /// Without: tracks attachment state for userspace fallback.
    #[cfg(feature = "kernel-attach")]
    pub fn attach(&mut self, interface: &str) -> Result<()> {
        self.attach_with_mode(interface, XdpAttachMode::Generic)
    }

    #[cfg(not(feature = "kernel-attach"))]
    pub fn attach(&mut self, interface: &str) -> Result<()> {
        self.attach_with_mode(interface, XdpAttachMode::Generic)
    }

    /// Set the hardware offload policy
    pub fn set_offload_policy(&mut self, policy: OffloadPolicy) {
        self.offload_policy = policy;
    }

    /// Attach with a specific XDP mode (Native/Generic/Offload)
    ///
    /// When mode is `Offload`, detects NIC capabilities and resolves the
    /// effective mode based on the current `OffloadPolicy`:
    /// - NIC supports offload: proceed with HW_MODE
    /// - NIC does not support offload + `Required`: return error
    /// - NIC does not support offload + `Opportunistic`/`Disabled`: fall back to Native
    pub fn attach_with_mode(&mut self, interface: &str, mode: XdpAttachMode) -> Result<()> {
        let effective_mode = match mode {
            XdpAttachMode::Offload => {
                let nic = NicCapabilities::detect(interface);
                if nic.supports_xdp_offload {
                    tracing::info!(
                        "NIC {} (driver: {}) supports XDP offload",
                        interface,
                        nic.driver_name
                    );
                    XdpAttachMode::Offload
                } else {
                    match self.offload_policy {
                        OffloadPolicy::Required => {
                            return Err(anyhow!(
                                "NIC {} (driver: {}) does not support XDP offload and policy is Required",
                                interface,
                                if nic.driver_name.is_empty() { "unknown" } else { &nic.driver_name }
                            ));
                        }
                        _ => {
                            tracing::info!(
                                "NIC {} (driver: {}) does not support XDP offload, falling back to native",
                                interface,
                                if nic.driver_name.is_empty() { "unknown" } else { &nic.driver_name }
                            );
                            XdpAttachMode::Native
                        }
                    }
                }
            }
            other => other,
        };

        #[cfg(feature = "kernel-attach")]
        {
            if self.available {
                self.try_kernel_attach(interface, effective_mode)?;
            }
        }

        // Track attachment regardless of kernel/userspace mode
        let prog = AttachedProgram {
            _interface: interface.to_string(),
            _attach_mode: effective_mode,
        };
        self.attached.write().insert(interface.to_string(), prog);

        // Push all currently-known policies into the kernel `policy_map`
        // (real aya writes under kernel-attach; no-op otherwise). This is
        // the actual population — the former PolicyManager::sync_to_kernel
        // "Would sync..." stub only validated byte formatting and never
        // held a BPF handle. When the BPF program is not loaded (userspace
        // fallback) sync_policies_to_bpf is a graceful no-op.
        self.sync_policies_to_bpf()?;

        tracing::info!(
            "XDP manager attached to {} ({} mode)",
            interface,
            if self
                .kernel_attachment
                .read()
                .as_ref()
                .is_some_and(|k| k.interface == interface)
            {
                "kernel"
            } else {
                "userspace"
            }
        );

        Ok(())
    }

    pub fn attach_with_object_required(
        &mut self,
        i: &str,
        mode: XdpAttachMode,
        obj: &std::path::Path,
    ) -> Result<XdpKernelAttachment> {
        #[cfg(feature = "kernel-attach")]
        {
            use aya::programs::{Xdp, XdpFlags};
            anyhow::ensure!(self.kernel_attachment.read().is_none(), "already attached");
            anyhow::ensure!(self.available && obj.is_file(), "no bpffs or obj");
            let c_if = std::ffi::CString::new(i)?;
            let ifindex = unsafe { libc::if_nametoindex(c_if.as_ptr()) }; // SAFETY: CString
            anyhow::ensure!(ifindex != 0, "Unknown interface: {i}");
            let mut bpf = aya::Bpf::load_file(obj)?;
            let (hm, st) = ("hypermesh_xdp_filter", "stoq_xdp_filter");
            let name = if bpf.program(hm).is_some() { hm } else { st };
            let xdp =
                <&mut Xdp>::try_from(bpf.program_mut(name).ok_or_else(|| anyhow!("no prog"))?)?;
            xdp.load()?;
            let flags = match mode {
                XdpAttachMode::Native => XdpFlags::default(),
                XdpAttachMode::Generic => XdpFlags::SKB_MODE,
                XdpAttachMode::Offload => XdpFlags::HW_MODE,
            };
            xdp.attach(i, flags)?;
            let info = kernel::program_info(std::os::fd::AsFd::as_fd(xdp.fd()?))?;
            let att = XdpKernelAttachment {
                object_path: obj.to_path_buf(),
                prog_name: name.into(),
                prog_id: info.id,
                prog_type: info.prog_type,
                prog_tag: info.tag,
                interface: i.into(),
                ifindex,
                attach_mode: mode,
                map_ids: info.map_ids,
            };
            *self.bpf.lock() = Some(bpf);
            *self.kernel_attachment.write() = Some(att.clone());
            self.attached.write().insert(i.into(), Default::default());
            self.sync_policies_to_bpf()
                .inspect_err(|_| drop(self.detach(i)))?;
            self.gate
                .start(att.clone(), Arc::clone(&self.bpf))
                .inspect_err(|_| drop(self.detach(i)))?;
            Ok(att)
        }
        #[cfg(not(feature = "kernel-attach"))]
        Err(anyhow!("{i} ({mode:?}, {:?}) needs kernel-attach", obj))
    }
    #[cfg(feature = "kernel-attach")]
    fn try_kernel_attach(&mut self, interface: &str, mode: XdpAttachMode) -> Result<()> {
        if let Some(p) = Self::default_object_paths()
            .iter()
            .map(std::path::Path::new)
            .find(|p| p.is_file())
        {
            if let Err(e) = self.attach_with_object_required(interface, mode, p) {
                tracing::warn!("XDP kernel attach failed ({}): {e}", p.display());
            }
        }

        Ok(())
    }
    pub fn kernel_attachment(&self) -> Option<XdpKernelAttachment> {
        self.kernel_attachment.read().clone()
    }
    pub fn binding_gate(&self) -> &BindingGate {
        &self.gate
    }
    pub fn has_attachments(&self) -> bool {
        !self.attached.read().is_empty() || self.kernel_attachment.read().is_some()
    }

    /// Detach XDP program from a specific interface
    pub fn detach(&mut self, interface: &str) -> Result<()> {
        if self.attached.write().remove(interface).is_some() {
            tracing::info!("XDP program detached from {}", interface);
        }
        let mut a = self.kernel_attachment.write();
        if a.take_if(|k| k.interface == interface).is_some() {
            self.gate.stop();
            #[cfg(feature = "kernel-attach")]
            self.bpf.lock().take();
        }
        Ok(())
    }

    /// Detach all XDP programs
    pub fn detach_all(&mut self) -> Result<()> {
        self.gate.stop();
        self.attached.write().clear();
        self.kernel_attachment.write().take();

        #[cfg(feature = "kernel-attach")]
        {
            if self.bpf.lock().take().is_some() {
                tracing::info!("eBPF programs unloaded from kernel");
            }
        }

        tracing::info!("All XDP programs detached");
        Ok(())
    }

    // -------------------------------------------------------------------
    // Kernel map operations
    // -------------------------------------------------------------------

    /// Update XDP filter rules in kernel map
    #[allow(unused_variables)]
    pub fn update_filter(
        &mut self,
        src_ip: [u8; 16],
        dst_ip: [u8; 16],
        action: XdpAction,
    ) -> Result<()> {
        #[cfg(feature = "kernel-attach")]
        {
            let mut guard = self.bpf.lock();
            if let Some(ref mut bpf) = *guard {
                use aya::maps::HashMap as BpfHashMap;

                let mut key = [0u8; 32];
                key[..16].copy_from_slice(&src_ip);
                key[16..].copy_from_slice(&dst_ip);

                let action_val: u32 = action as u32;

                if let Some(map) = bpf.map_mut("filter_map") {
                    match BpfHashMap::<_, [u8; 32], u32>::try_from(map) {
                        Ok(mut filter_map) => {
                            filter_map
                                .insert(key, action_val, 0)
                                .map_err(|e| anyhow!("Failed to update filter map: {}", e))?;
                            tracing::debug!("Updated XDP filter rule");
                        }
                        Err(e) => {
                            tracing::warn!("Failed to access filter_map: {}", e);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Read current statistics from XDP maps
    pub fn get_stats(&self) -> XdpStats {
        self.stats.read().clone()
    }

    pub fn read_kernel_stats(&self) -> Result<XdpStats> {
        #[cfg(feature = "kernel-attach")]
        {
            let g = self.bpf.lock();
            let b = g.as_ref().ok_or_else(|| anyhow!("no kernel XDP"))?;
            let m = b.map("stats_map").ok_or_else(|| anyhow!("no stats_map"))?;
            let a = aya::maps::PerCpuArray::<_, [u64; 4]>::try_from(m)?;
            let mut s = XdpStats::default();
            for v in a.get(&0, 0)?.iter() {
                s.packets_passed += v[0];
                s.packets_dropped += v[1];
                s.packets_redirected += v[2];
            }
            Ok(s)
        }
        #[cfg(not(feature = "kernel-attach"))]
        Err(anyhow!("kernel-attach required"))
    }
    pub fn read_connection_map_packets(&self, port: u16) -> Result<u64> {
        #[cfg(feature = "kernel-attach")]
        {
            let g = self.bpf.lock();
            let b = g.as_ref().ok_or_else(|| anyhow!("no kernel XDP"))?;
            let m = b.map("connection_map").ok_or_else(|| anyhow!("no map"))?;
            let want = u32::from(port.to_be()).to_ne_bytes();
            let cm = aya::maps::HashMap::<_, [u8; 40], [u64; 3]>::try_from(m)?;
            cm.iter().try_fold(0u64, |n, r| {
                let (k, i) = r?;
                Ok(n + i[0] * u64::from(k[32..36] == want || k[36..40] == want))
            })
        }
        #[cfg(not(feature = "kernel-attach"))]
        Err(anyhow!("kernel-attach required ({port})"))
    }
    /// Update stats by reading from kernel eBPF maps
    pub fn update_stats(&mut self) -> Result<()> {
        #[cfg(feature = "kernel-attach")]
        {
            let mut guard = self.bpf.lock();
            if let Some(ref mut bpf) = *guard {
                use aya::maps::PerCpuArray;

                // The kernel `struct xdp_stats` is still 4x u64 on the wire,
                // but `bytes_processed` (values[3]) is intentionally never
                // written in-kernel (the kernel cannot see the encrypted QUIC
                // payload), so it is not aggregated or surfaced.
                if let Some(map) = bpf.map_mut("stats_map") {
                    if let Ok(stats_array) = PerCpuArray::<_, [u64; 4]>::try_from(map) {
                        if let Ok(per_cpu_values) = stats_array.get(&0, 0) {
                            let mut aggregated = XdpStats::default();
                            for values in per_cpu_values.iter() {
                                aggregated.packets_passed += values[0];
                                aggregated.packets_dropped += values[1];
                                aggregated.packets_redirected += values[2];
                            }
                            *self.stats.write() = aggregated;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Sync all policies from the `PolicyManager` into the kernel `policy_map`.
    ///
    /// The kernel `policy_map` is keyed by the 16-byte IPv6 source address
    /// (matching the C program's per-source lookup) with a 16-byte
    /// `policy_value` (4x u32 LE). Connection IDs stored in the
    /// `PolicyManager` are the low 8 bytes of a `NetworkId` /
    /// source-derived key; here we zero-extend the u64 key to a 16-byte
    /// address slot so the same policy applies to every source in that
    /// network until a per-source override is written via
    /// [`Self::update_policy_for_source`].
    ///
    /// When `kernel-attach` is not enabled this is a no-op returning `Ok(())`.
    #[cfg(feature = "kernel-attach")]
    pub fn sync_policies_to_bpf(&self) -> Result<()> {
        let mut guard = self.bpf.lock();
        let Some(ref mut bpf) = *guard else {
            return Ok(());
        };
        use aya::maps::HashMap as BpfHashMap;

        if let Some(map) = bpf.map_mut("policy_map") {
            match BpfHashMap::<_, [u8; 16], [u8; 16]>::try_from(map) {
                Ok(mut bpf_map) => {
                    let policies = self.policy_manager.get_all_policies();
                    for (conn_id, policy) in &policies {
                        // Zero-extend the u64 policy key into a 16-byte
                        // source-address slot (low 8 bytes = conn_id LE).
                        let mut key = [0u8; 16];
                        key[..8].copy_from_slice(&conn_id.to_le_bytes());
                        let bytes = policy_to_bytes(policy);
                        bpf_map.insert(key, bytes, 0).map_err(|e| {
                            anyhow!("Failed to insert policy for conn {}: {}", conn_id, e)
                        })?;
                    }
                    tracing::debug!("Synced {} policies to kernel BPF map", policies.len());
                }
                Err(e) => {
                    tracing::warn!("Failed to access policy_map: {}", e);
                }
            }
        }
        Ok(())
    }

    #[cfg(not(feature = "kernel-attach"))]
    pub fn sync_policies_to_bpf(&self) -> Result<()> {
        tracing::debug!(
            "kernel-attach not enabled; policy sync is userspace-only ({} policies)",
            self.policy_manager.policy_count()
        );
        Ok(())
    }

    /// Write a per-source `policy_value` into the kernel `policy_map`.
    ///
    /// P5 unification: called when userspace authenticates a peer so the
    /// kernel gate keys on the SAME IPv6 source P1 authorized. Under
    /// `kernel-attach` this is a real aya map write; otherwise a no-op.
    #[allow(unused_variables)]
    pub fn update_policy_for_source(
        &self,
        src_ip: [u8; 16],
        policy: &crate::policy_maps::ValidationPolicy,
    ) -> Result<()> {
        #[cfg(feature = "kernel-attach")]
        {
            let mut guard = self.bpf.lock();
            if let Some(ref mut bpf) = *guard {
                use aya::maps::HashMap as BpfHashMap;
                if let Some(map) = bpf.map_mut("policy_map") {
                    match BpfHashMap::<_, [u8; 16], [u8; 16]>::try_from(map) {
                        Ok(mut m) => {
                            let bytes = policy_to_bytes(policy);
                            m.insert(src_ip, bytes, 0).map_err(|e| {
                                anyhow!("Failed to write policy_map for source: {}", e)
                            })?;
                            tracing::debug!(
                                "policy_map[src] requires_pos={} written",
                                policy.requires_pos
                            );
                        }
                        Err(e) => tracing::warn!("policy_map access failed: {}", e),
                    }
                }
            }
        }
        Ok(())
    }

    /// Write an asset-hash registry entry into the kernel `asset_hash_map`.
    ///
    /// Keyed by the 32-byte BLAKE3 content hash — the SAME content address
    /// P1's userspace gate registers — so the kernel can reject transfers
    /// referencing unregistered assets at wire speed. Real aya write under
    /// `kernel-attach`, no-op otherwise.
    #[allow(unused_variables)]
    pub fn update_asset_hash_map(
        &self,
        content_hash: [u8; 32],
        shard_count: u32,
        registered: bool,
    ) -> Result<()> {
        #[cfg(feature = "kernel-attach")]
        {
            let mut guard = self.bpf.lock();
            if let Some(ref mut bpf) = *guard {
                use aya::maps::HashMap as BpfHashMap;
                if let Some(map) = bpf.map_mut("asset_hash_map") {
                    match BpfHashMap::<_, [u8; 32], [u8; 40]>::try_from(map) {
                        Ok(mut m) => {
                            let value =
                                asset_hash_entry_to_bytes(&content_hash, shard_count, registered);
                            m.insert(content_hash, value, 0)
                                .map_err(|e| anyhow!("Failed to write asset_hash_map: {}", e))?;
                            tracing::debug!(
                                "asset_hash_map[{}] registered={}",
                                hex::encode(&content_hash[..8]),
                                registered
                            );
                        }
                        Err(e) => tracing::warn!("asset_hash_map access failed: {}", e),
                    }
                }
            }
        }
        Ok(())
    }

    /// Write a PoS validation cache entry into the kernel `pos_header_map`.
    ///
    /// Keyed by the 16-byte IPv6 source address of an authenticated peer —
    /// the SAME fact P1 authenticates. `validated=1` means userspace
    /// completed cryptographic verification; the kernel then admits that
    /// source's HyperMesh traffic (subject to TTL). Real aya write under
    /// `kernel-attach`, no-op otherwise.
    #[allow(unused_variables)]
    pub fn update_pos_header_map(
        &self,
        src_ip: [u8; 16],
        validated: bool,
        algorithm: u8,
    ) -> Result<()> {
        #[cfg(feature = "kernel-attach")]
        {
            let mut guard = self.bpf.lock();
            if let Some(ref mut bpf) = *guard {
                use aya::maps::HashMap as BpfHashMap;
                if let Some(map) = bpf.map_mut("pos_header_map") {
                    match BpfHashMap::<_, [u8; 16], [u8; 24]>::try_from(map) {
                        Ok(mut m) => {
                            // last_validated is set to the kernel monotonic
                            // clock at write time; userspace cannot read
                            // bpf_ktime_get_ns() directly, so we approximate
                            // with CLOCK_MONOTONIC which shares the same base.
                            let now_ns = monotonic_now_ns()?;
                            let value = pos_validation_to_bytes(algorithm, validated, now_ns);
                            m.insert(src_ip, value, 0)
                                .map_err(|e| anyhow!("Failed to write pos_header_map: {}", e))?;
                            tracing::debug!("pos_header_map[src] validated={}", validated);
                        }
                        Err(e) => tracing::warn!("pos_header_map access failed: {}", e),
                    }
                }
            }
        }
        Ok(())
    }

    /// Write a matrix-routing forwarding rule into the kernel `routing_map`.
    ///
    /// Keyed by the raw 12-byte matrix position (3x f32 LE, exactly as it
    /// appears in the on-wire MATRIX extension header). The value carries
    /// the egress ifindex and an active flag driving the XDP_TX delegation
    /// branch (P5 step 6). Real aya write under `kernel-attach`, no-op
    /// otherwise.
    #[allow(unused_variables)]
    pub fn update_routing_map(
        &self,
        position_bytes: [u8; 12],
        egress_ifindex: u32,
        active: bool,
    ) -> Result<()> {
        #[cfg(feature = "kernel-attach")]
        {
            let mut guard = self.bpf.lock();
            if let Some(ref mut bpf) = *guard {
                use aya::maps::HashMap as BpfHashMap;
                if let Some(map) = bpf.map_mut("routing_map") {
                    match BpfHashMap::<_, [u8; 12], [u8; 8]>::try_from(map) {
                        Ok(mut m) => {
                            let mut value = [0u8; 8];
                            value[0..4].copy_from_slice(&egress_ifindex.to_le_bytes());
                            value[4..8].copy_from_slice(&(active as u32).to_le_bytes());
                            m.insert(position_bytes, value, 0)
                                .map_err(|e| anyhow!("Failed to write routing_map: {}", e))?;
                            tracing::debug!(
                                "routing_map[pos] egress_if={} active={}",
                                egress_ifindex,
                                active
                            );
                        }
                        Err(e) => tracing::warn!("routing_map access failed: {}", e),
                    }
                }
            }
        }
        Ok(())
    }

    /// Get the interface name this manager is attached to (first attached)
    pub fn interface(&self) -> Option<String> {
        self.attached.read().keys().next().cloned()
    }

    /// Get policy manager reference
    pub fn policy_manager(&self) -> &PolicyManager {
        &self.policy_manager
    }

    // -------------------------------------------------------------------
    // Kernel PoS config
    // -------------------------------------------------------------------

    /// Set kernel-side PoS validation configuration.
    ///
    /// With `kernel-attach`: serializes the config to a 24-byte blob and
    /// writes it to the `pos_config_map` BPF array map at index 0.
    ///
    /// Without `kernel-attach`: logs the config and returns Ok.
    #[allow(unused_variables)]
    pub fn set_kernel_pos_config(&mut self, config: &KernelPosConfig) -> Result<()> {
        #[cfg(feature = "kernel-attach")]
        {
            let mut guard = self.bpf.lock();
            if let Some(ref mut bpf) = *guard {
                use aya::maps::Array;

                if let Some(map) = bpf.map_mut("pos_config_map") {
                    match Array::<_, [u8; KernelPosConfig::SIZE]>::try_from(map) {
                        Ok(mut array) => {
                            let bytes = config.to_bytes();
                            array
                                .set(0, bytes, 0)
                                .map_err(|e| anyhow!("Failed to write pos_config_map: {}", e))?;
                            tracing::info!(
                                "Kernel PoS config synced: ttl={}ns, enabled={}",
                                config.validation_ttl_ns,
                                config.enabled
                            );
                        }
                        Err(e) => {
                            tracing::warn!("Failed to access pos_config_map: {}", e);
                        }
                    }
                }
            }
        }

        #[cfg(not(feature = "kernel-attach"))]
        {
            tracing::debug!(
                "kernel-attach not enabled; kernel PoS config stored locally \
                 (ttl={}ns, enabled={})",
                config.validation_ttl_ns,
                config.enabled
            );
        }

        Ok(())
    }
}

// -----------------------------------------------------------------------
// Binding admission lifecycle (ABI v2, programs/hm_binding.h)
// -----------------------------------------------------------------------

#[cfg(feature = "kernel-attach")]
type Loaded = Arc<parking_lot::Mutex<Option<aya::Bpf>>>;
/// Mirrors only bindings this manager wrote and the kernel still holds.
#[derive(Default)]
#[cfg_attr(not(feature = "kernel-attach"), allow(dead_code))]
struct Bindings {
    att: Option<XdpKernelAttachment>,
    /// The loaded object: verification and every write go through its descriptors.
    #[cfg(feature = "kernel-attach")]
    bpf: Loaded,
    deadlines: HashMap<BindingKey, Instant>,
    lost: Option<String>,
    stop: bool,
}
/// Admission, replacement, expiry, revocation and bootstrap accounting on one verified
/// attachment; every operation first re-verifies that attachment in the kernel.
#[derive(Default)]
pub struct BindingGate {
    table: parking_lot::Mutex<Bindings>,
    wake: parking_lot::Condvar,
    timer: parking_lot::Mutex<Option<std::thread::JoinHandle<()>>>,
}
impl BindingGate {
    /// Stop the expiry timer and forget the attachment; operations fail closed until `start`.
    fn stop(&self) {
        self.table.lock().stop = true;
        self.wake.notify_all();
        if let Some(Err(e)) = self.timer.lock().take().map(|t| t.join()) {
            tracing::error!("binding expiry timer panicked: {e:?}");
        }
        *self.table.lock() = Bindings::default();
    }
}
#[cfg(feature = "kernel-attach")]
mod kernel {
    use super::super::validation::bootstrap_to_bytes;
    use super::*;
    use anyhow::{bail, ensure, Context};
    use aya::maps::PerCpuArray;
    use aya::maps::{Array, HashMap as BpfHashMap, IterableMap, Map, MapData, MapError};
    use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
    use EnforcementError::{Lost, NotAttached, Rejected};
    type Enforced<T> = std::result::Result<T, EnforcementError>;
    type Binding = (BindingKey, BindingState, Instant);
    type Key = [u8; HM_KEY_LEN];
    type Maps<'a> = (
        BpfHashMap<&'a mut MapData, Key, [u8; HM_VALUE_LEN]>,
        Array<&'a mut MapData, [u8; HM_BOOTSTRAP_LEN]>,
        PerCpuArray<&'a mut MapData, u64>,
    );
    const NOEXIST: u64 = 1; // BPF_NOEXIST
    const EXIST: u64 = 2; // BPF_EXIST

    impl Bindings {
        /// Verify the kernel, then delete bindings past deadline; any failure is sticky loss.
        fn check<'b>(&mut self, bpf: Option<&'b mut aya::Bpf>) -> Enforced<Maps<'b>> {
            let att = self.att.clone().ok_or(NotAttached)?;
            if let Some(why) = &self.lost {
                return Err(Lost(why.clone()));
            }
            let now = Instant::now();
            let due: Vec<_> = self.deadlines.iter().filter(|e| *e.1 <= now).collect();
            let due: Vec<BindingKey> = due.into_iter().map(|e| *e.0).collect();
            let held = bpf.ok_or_else(|| anyhow!("loaded object released"));
            let checked = held.and_then(|bpf| verify_kernel(&att, bpf));
            let checked = checked.and_then(|mut m| self.delete(&mut m, &due).map(|_| m));
            checked.map_err(|e| Lost(self.lost.insert(format!("{e:#}")).clone()))
        }
        /// `check` through the object this table holds; used by the expiry timer.
        fn sweep(&mut self) -> Enforced<()> {
            let loaded = Arc::clone(&self.bpf);
            let mut bpf = loaded.lock();
            self.check(bpf.as_mut()).map(drop)
        }
        /// Kernel-delete `keys`; Ok only once the kernel holds none of them.
        fn delete(&mut self, maps: &mut Maps, keys: &[BindingKey]) -> Result<()> {
            for key in keys {
                remove_entry(maps, &key.to_map_bytes()).with_context(|| format!("{key:?}"))?;
                self.deadlines.remove(key);
            }
            Ok(())
        }
        fn put(&mut self, maps: &mut Maps, (key, y, until): Binding, flags: u64) -> Result<()> {
            let value = y.to_map_bytes(kernel_deadline(until)?);
            maps.0.insert(key.to_map_bytes(), value, flags)?;
            self.deadlines.insert(key, until);
            Ok(())
        }
    }

    /// `until` on the kernel's clock. CLOCK_MONOTONIC is read before `Instant::now()`, so the gap
    /// between the two reads can only make the kernel deadline earlier than `until`, never later.
    fn kernel_deadline(until: Instant) -> Result<u64> {
        let kernel_now = monotonic_now_ns()?;
        let left = until.saturating_duration_since(Instant::now());
        ensure!(!left.is_zero(), "binding expired on entry");
        let deadline = kernel_now.checked_add(u64::try_from(left.as_nanos())?);
        deadline.context("binding deadline past the kernel clock")
    }

    /// Kernel-delete one entry; Ok only once the kernel no longer holds it.
    fn remove_entry(maps: &mut Maps, key: &Key) -> Result<()> {
        let removed = maps.0.remove(key);
        let gone = matches!(maps.0.get(key, 0), Err(MapError::KeyNotFound));
        ensure!(gone, "kernel kept the entry: {removed:?}");
        Ok(())
    }

    /// Every kernel entry of `session`, whoever wrote it.
    fn session_entries(maps: &Maps, session: &[u8; 32]) -> Result<Vec<Key>> {
        let mut held = Vec::new();
        for key in maps.0.keys() {
            held.extend(Some(key?).filter(|k| k[..32] == session[..]));
        }
        Ok(held)
    }

    /// Write {budget, spent: 0} and require the kernel to read back `budget`.
    fn grant(maps: &mut Maps, budget: u64) -> Result<GateAccounting> {
        let acc = account(maps, Some(budget))?;
        ensure!(acc.budget == budget, "bootstrap read {acc:?}");
        Ok(acc)
    }

    /// Optionally write {budget: grant, spent: 0}, then read that entry and the counters.
    fn account(maps: &mut Maps, grant: Option<u64>) -> Result<GateAccounting> {
        if let Some(budget) = grant {
            maps.1.set(0, bootstrap_to_bytes(budget, 0), 0)?;
        }
        let (entry, mut acc) = (maps.1.get(&0, 0)?, GateAccounting::default());
        acc.budget = u64::from_ne_bytes(entry[..8].try_into()?);
        acc.spent = u64::from_ne_bytes(entry[8..].try_into()?);
        for (index, counter) in (0u32..).zip(&mut acc.counters) {
            *counter = maps.2.get(&index, 0)?.iter().sum();
        }
        Ok(acc)
    }

    impl BindingGate {
        fn run<T>(&self, op: impl FnOnce(&mut Bindings, &mut Maps) -> Result<T>) -> Enforced<T> {
            let mut table = self.table.lock();
            let loaded = Arc::clone(&table.bpf);
            let mut bpf = loaded.lock();
            let mut maps = table.check(bpf.as_mut())?;
            let out = op(&mut table, &mut maps);
            self.wake.notify_all();
            out.map_err(|e| Rejected(format!("{e:#}")))
        }
        /// Adopt a fresh attachment of `bpf`: verified, bootstrap read back {0, 0}, timer running.
        pub(super) fn start(self: &Arc<Self>, att: XdpKernelAttachment, bpf: Loaded) -> Result<()> {
            self.stop();
            let mut table = self.table.lock();
            (table.att, table.bpf) = (Some(att), bpf);
            drop(table);
            let zero = self.run(|_, maps| account(maps, Some(0)))?;
            let read = (zero.budget, zero.spent);
            ensure!(read == (0, 0), "bootstrap read {read:?}");
            let gate = Arc::clone(self);
            let timer = std::thread::Builder::new().name("hm-binding-expiry".into());
            *self.timer.lock() = Some(timer.spawn(move || gate.expire())?);
            Ok(())
        }
        /// The owned timer: deletes each kernel entry at its CLOCK_MONOTONIC deadline.
        fn expire(&self) {
            let halted = |e: &EnforcementError| tracing::error!("binding expiry halted: {e}");
            let mut table = self.table.lock();
            while !table.stop {
                let next = table.deadlines.values().min().copied();
                match next.filter(|_| table.lost.is_none()) {
                    Some(at) if at <= Instant::now() => drop(table.sweep().inspect_err(halted)),
                    Some(at) => drop(self.wake.wait_until(&mut table, at)),
                    None => self.wake.wait(&mut table),
                }
            }
        }
        /// Re-verify against the kernel now; returns the attachment it proved.
        pub fn verify(&self) -> Enforced<XdpKernelAttachment> {
            self.run(|table, _| table.att.clone().ok_or_else(|| anyhow!("detached")))
        }
        /// Admit a new binding until `until`; the kernel refuses a key it already holds.
        pub fn admit(&self, key: BindingKey, y: BindingState, until: Instant) -> Enforced<()> {
            self.run(|table, maps| table.put(maps, (key, y, until), NOEXIST))
        }
        /// Replace `old`: the same key is one kernel write (old or new, never absent); another
        /// key, such as a changed commitment, revokes `old` before it is admitted.
        pub fn replace(&self, old: &BindingKey, new: Binding) -> Enforced<()> {
            self.run(|table, maps| {
                if *old == new.0 {
                    return table.put(maps, new, EXIST);
                }
                table.delete(maps, &[*old])?;
                table.put(maps, new, NOEXIST)
            })
        }
        /// Revoke one binding; Ok only once the kernel holds no such entry.
        pub fn revoke(&self, key: &BindingKey) -> Enforced<()> {
            self.run(|table, maps| table.delete(maps, &[*key]))
        }
        /// Revoke every kernel entry of a session, every commitment and direction, whoever wrote
        /// it; Ok only once the kernel holds none. Returns how many entries the kernel held.
        pub fn revoke_session(&self, session: &[u8; 32]) -> Enforced<usize> {
            self.run(|table, maps| {
                let held = session_entries(maps, session)?;
                for key in &held {
                    remove_entry(maps, key).context("session entry")?;
                }
                table.deadlines.retain(|k, _| k.session_id != *session);
                let left = session_entries(maps, session)?.len();
                ensure!(left == 0, "kernel still binds the session {left} times");
                Ok(held.len())
            })
        }
        /// Explicitly grant 1..=MAX_BOOTSTRAP_GRANT admissions: budget = units, spent = 0.
        pub fn replenish(&self, units: u64) -> Enforced<GateAccounting> {
            self.run(|_, maps| {
                let range = 1..=MAX_BOOTSTRAP_GRANT;
                ensure!(range.contains(&units), "grant {units} outside {range:?}");
                grant(maps, units)
            })
        }
        /// Withdraw any unspent grant: budget and spent back to 0, so claimless traffic is
        /// denied until the next explicit replenish.
        pub fn withdraw_bootstrap(&self) -> Enforced<GateAccounting> {
            self.run(|_, maps| grant(maps, 0))
        }
        /// Bootstrap entry and counters. Count admissions by HM_CTR_BOOTSTRAP_ADMIT: concurrent
        /// attempts can push `spent` past `budget`; admissions cannot pass it.
        pub fn accounting(&self) -> Enforced<GateAccounting> {
            self.run(|_, maps| account(maps, None))
        }
    }

    /// Ask the kernel which program the interface runs now (RTM_GETLINK) and require it to be
    /// the program this manager holds, with the identity recorded at attach and the ABI v2 maps.
    /// Every property is what the kernel reports for a descriptor held here
    /// (BPF_OBJ_GET_INFO_BY_FD); nothing is opened by id or read from loader bookkeeping.
    fn verify_kernel<'b>(att: &XdpKernelAttachment, bpf: &'b mut aya::Bpf) -> Result<Maps<'b>> {
        let running = netlink_xdp_prog_id(att.ifindex, att.attach_mode)?;
        let held = bpf.program(&att.prog_name);
        let held = held.ok_or_else(|| anyhow!("{} released", att.prog_name))?;
        let prog = program_info(held.fd()?.as_fd())?;
        let ids = (running, prog.id, att.prog_id);
        ensure!(
            ids.0 == ids.2 && ids.1 == ids.2,
            "attached, held, recorded: {ids:?}"
        );
        let name = &att.prog_name.as_bytes()[..att.prog_name.len().min(15)]; // BPF_OBJ_NAME_LEN - 1
        let seen = (prog.prog_type, &prog.name[..], &prog.tag);
        ensure!(
            seen == (att.prog_type, name, &att.prog_tag),
            "program {running} changed: {seen:?}"
        );
        gate_maps(bpf, &prog.map_ids)
    }

    /// The held gate maps, each as the kernel reports it: name, type, key and value size,
    /// max_entries and flags exactly HM_GATE_MAPS, and among the verified program's maps.
    fn gate_maps<'b>(bpf: &'b mut aya::Bpf, used: &[u32]) -> Result<Maps<'b>> {
        let mut found: [Option<&mut Map>; 3] = Default::default();
        for (name, map) in bpf.maps_mut() {
            if let Some(i) = HM_GATE_MAPS.iter().position(|m| m.0 == name) {
                found[i] = Some(map);
            }
        }
        let [Some(h), Some(b), Some(s)] = found else {
            bail!("loaded object lacks a gate map");
        };
        let maps: Maps<'b> = (h.try_into()?, b.try_into()?, s.try_into()?);
        let held = [maps.0.map(), maps.1.map(), maps.2.map()];
        for (data, (name, spec)) in held.into_iter().zip(HM_GATE_MAPS) {
            let info = data.info()?;
            let (t, k, v) = (info.map_type(), info.key_size(), info.value_size());
            let props = (t, k, v, info.max_entries(), info.map_flags());
            ensure!(
                (info.name(), props) == (name.as_bytes(), spec),
                "{name} is {props:?}"
            );
            let id = info.id();
            ensure!(used.contains(&id), "{name} {id} is not the program's");
        }
        Ok(maps)
    }

    /// What the kernel reports for a program descriptor this process holds.
    pub(super) struct KernelProgram {
        pub(super) id: u32,
        pub(super) prog_type: u32,
        pub(super) tag: String,
        pub(super) name: Vec<u8>,
        pub(super) map_ids: Vec<u32>,
    }

    /// BPF_OBJ_GET_INFO_BY_FD on `fd`: struct bpf_prog_info through name[16], with map ids.
    pub(super) fn program_info(fd: BorrowedFd<'_>) -> Result<KernelProgram> {
        let mut map_ids = [0u32; 64]; // MAX_USED_MAPS
        let mut info = [0u8; 80]; // type, id, tag[8] .. nr_map_ids @52, map_ids @56, name @64
        info[52..56].copy_from_slice(&64u32.to_ne_bytes());
        info[56..64].copy_from_slice(&(map_ids.as_mut_ptr() as u64).to_ne_bytes());
        let mut attr = [0u8; 16]; // bpf_attr.info: bpf_fd, info_len, info
        attr[..4].copy_from_slice(&fd.as_raw_fd().to_ne_bytes());
        attr[4..8].copy_from_slice(&80u32.to_ne_bytes());
        attr[8..].copy_from_slice(&(info.as_mut_ptr() as u64).to_ne_bytes());
        const BPF_OBJ_GET_INFO_BY_FD: libc::c_long = 15;
        // SAFETY: `attr` points at `info` (80 writable bytes), which points at `map_ids` (64
        // writable u32); both outlive the call and the kernel writes no further than that.
        let rc = unsafe { libc::syscall(libc::SYS_bpf, BPF_OBJ_GET_INFO_BY_FD, attr.as_ptr(), 16) };
        let error = std::io::Error::last_os_error;
        ensure!(rc == 0, "BPF_OBJ_GET_INFO_BY_FD: {}", error());
        let word = |at: usize| u32::from_ne_bytes(info[at..at + 4].try_into().unwrap_or_default());
        let used = word(52) as usize;
        let name = info[64..].split(|b| *b == 0).next().unwrap_or_default();
        ensure!(used <= map_ids.len(), "program uses {used} maps");
        Ok(KernelProgram {
            id: word(4),
            prog_type: word(0),
            tag: format!("{:016x}", u64::from_be_bytes(info[8..16].try_into()?)),
            name: name.to_vec(),
            map_ids: map_ids[..used].to_vec(),
        })
    }

    /// XDP program id the kernel reports on `ifindex` for `mode` (RTM_GETLINK); 0 when none.
    fn netlink_xdp_prog_id(ifindex: u32, mode: XdpAttachMode) -> Result<u32> {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        let last_os = std::io::Error::last_os_error;
        let kind = libc::SOCK_RAW | libc::SOCK_CLOEXEC;
        // SAFETY: socket(2) with constant arguments; a valid result is owned right below.
        let raw = unsafe { libc::socket(libc::AF_NETLINK, kind, libc::NETLINK_ROUTE) };
        ensure!(raw >= 0, "netlink socket: {}", last_os());
        // SAFETY: `raw` is a fresh descriptor that nothing else owns.
        let sock = unsafe { OwnedFd::from_raw_fd(raw) };
        let mut msg = vec![0u8; 1 << 16]; // nlmsghdr, then ifinfomsg with ifi_index at byte 20
        msg[..4].copy_from_slice(&32u32.to_ne_bytes());
        msg[4..6].copy_from_slice(&libc::RTM_GETLINK.to_ne_bytes());
        msg[6..8].copy_from_slice(&(libc::NLM_F_REQUEST as u16).to_ne_bytes());
        msg[20..24].copy_from_slice(&ifindex.to_ne_bytes());
        // SAFETY: `msg` is valid for 32 bytes to send and for its full length to receive into.
        let sent = unsafe { libc::send(sock.as_raw_fd(), msg.as_ptr().cast(), 32, 0) };
        let got = unsafe { libc::recv(sock.as_raw_fd(), msg.as_mut_ptr().cast(), msg.len(), 0) };
        ensure!(sent == 32 && got >= 32, "netlink: {}", last_os());
        let u32_at = |at: usize| u32::from_ne_bytes(msg[at..at + 4].try_into().unwrap_or_default());
        let reply = (u16::from_ne_bytes([msg[4], msg[5]]), u32_at(20));
        ensure!(
            reply == (libc::RTM_NEWLINK, ifindex),
            "netlink reply {reply:?}"
        );
        let end = (u32_at(0) as usize).min(got as usize);
        let xdp = netlink_attr(&msg, 32, end, libc::IFLA_XDP);
        let kind = [5, 6, 7][mode as usize]; // IFLA_XDP_{DRV,SKB,HW}_PROG_ID
        let prog = xdp.and_then(|(at, end)| netlink_attr(&msg, at, end, kind));
        Ok(prog.map_or(0, |(at, _)| u32_at(at)))
    }

    /// Payload span of netlink attribute `kind` among the attributes in `msg[at..end]`.
    fn netlink_attr(msg: &[u8], mut at: usize, end: usize, kind: u16) -> Option<(usize, usize)> {
        let u16_at = |at: usize| u16::from_ne_bytes([msg[at], msg[at + 1]]);
        while at + 8 <= end && u16_at(at) >= 4 {
            let len = usize::from(u16_at(at));
            if u16_at(at + 2) & 0x3fff == kind {
                return Some((at + 4, (at + len).min(end)));
            }
            at += (len + 3) & !3;
        }
        None
    }
}

impl Drop for XdpManager {
    fn drop(&mut self) {
        let _ = self.detach_all();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_required_attach_maps_and_detach_isolation() {
        let mut m = XdpManager::new(PolicyManager::new().expect("pm")).expect("m");
        let (g, miss) = (XdpAttachMode::Generic, std::path::Path::new("/no.o"));
        let non_elf = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert!(m.attach_with_object_required("lo", g, miss).is_err());
        assert!(m.attach_with_object_required("no_if", g, &non_elf).is_err());
        assert!(m.attach_with_object_required("lo", g, &non_elf).is_err());
        assert!(m.kernel_attachment().is_none() && m.read_kernel_stats().is_err());
        assert!(m.read_connection_map_packets(9292).is_err());
        let mut att = XdpKernelAttachment::default();
        att.interface.push('a');
        *m.kernel_attachment.write() = Some(att.clone());
        m.attached.write().insert("a".into(), Default::default());
        m.attached.write().insert("b".into(), Default::default());
        assert!(m.detach("b").is_ok() && m.has_attachments());
        let k = cfg!(feature = "kernel-attach");
        let exp = if k { "already" } else { "kernel-attach" };
        let e = m.attach_with_object_required("c", g, miss).expect_err("g");
        assert!(e.to_string().contains(exp) && m.kernel_attachment() == Some(att));
        assert!(m.detach("a").is_ok() && m.kernel_attachment().is_none() && !m.has_attachments());
    }
}
