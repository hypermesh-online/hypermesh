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

use super::types::*;

mod kernel_maps;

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

    /// Get the interface name this manager is attached to (first attached)
    pub fn interface(&self) -> Option<String> {
        self.attached.read().keys().next().cloned()
    }

    /// Get policy manager reference
    pub fn policy_manager(&self) -> &PolicyManager {
        &self.policy_manager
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
mod kernel;

impl Drop for XdpManager {
    fn drop(&mut self) {
        let _ = self.detach_all();
    }
}
#[cfg(test)]
#[path = "tests/manager.rs"]
mod tests;
