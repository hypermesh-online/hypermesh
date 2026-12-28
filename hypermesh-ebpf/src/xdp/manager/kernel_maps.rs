// Copyright (C) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What is read from the kernel's maps and written to them.

use anyhow::{anyhow, Result};

#[cfg(feature = "kernel-attach")]
use super::monotonic_now_ns;
use super::XdpManager;
use crate::xdp::types::*;
#[cfg(feature = "kernel-attach")]
use crate::xdp::validation::{asset_hash_entry_to_bytes, policy_to_bytes, pos_validation_to_bytes};

impl XdpManager {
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
