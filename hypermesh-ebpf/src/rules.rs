// Copyright (C) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The rules packets are held to: tiers, peers, routes, assets.

use hypermesh_lib::{ContentHash, MatrixPosition, NetworkId, PrivacyMode};

use super::{
    matrix_position_to_wire_bytes, EbpfError, HyperMeshEbpf, MatrixPositionKey, ShardMetadata,
};
use crate::policy_maps::ValidationPolicy;
use crate::xdp::KernelPosConfig;

impl HyperMeshEbpf {
    // -------------------------------------------------------------------
    // Configuration (called by blockmatrix/trustchain)
    // -------------------------------------------------------------------

    /// Set privacy tier policy for a network
    #[allow(unused_variables)]
    pub fn set_privacy_tier(&self, network: NetworkId, tier: PrivacyMode) -> Result<(), EbpfError> {
        let ebpf_tier = tier.to_ebpf_u8();
        let policy = ValidationPolicy::for_privacy_tier(ebpf_tier);

        // Use first 8 bytes of NetworkId as connection key
        let net_bytes = &network.0;
        let key = u64::from_le_bytes([
            net_bytes[0],
            net_bytes[1],
            net_bytes[2],
            net_bytes[3],
            net_bytes[4],
            net_bytes[5],
            net_bytes[6],
            net_bytes[7],
        ]);

        self.policy_manager.set_policy(key, policy);
        tracing::debug!("Privacy tier set for network: ebpf_u8={}", ebpf_tier);

        // Push the updated policy set into the kernel `policy_map` so the
        // per-source gate reflects the network's privacy tier. No-op when
        // the XDP program is not attached (userspace-only tier).
        if let Some(ref xdp) = self.xdp_manager {
            xdp.sync_policies_to_bpf()
                .map_err(|e| EbpfError::Xdp(e.to_string()))?;
        }

        Ok(())
    }

    /// Mark an authenticated peer's source address as PoS-validated in the
    /// kernel maps.
    ///
    /// P5 unification: call this from the SAME event that registers an
    /// authenticated peer in userspace (`register_authenticated_peer`).
    /// It writes:
    ///   - `pos_header_map[src_ip].validated = 1` (the kernel fast-path
    ///     admits this source's HyperMesh traffic), and
    ///   - `policy_map[src_ip].requires_pos = 1` (so the gate is armed for
    ///     that source),
    ///
    /// keyed on the SAME IPv6 source address P1 authenticated. Removing a
    /// peer (`valid = false`) marks the source invalid. No-op (graceful)
    /// when the XDP program is not attached.
    ///
    /// `algorithm` is the signing algorithm indicator (0x01 FALCON, 0x02
    /// Ed25519, 0x03 ECDSA); HyperMesh peers use FALCON-1024.
    pub fn set_peer_pos_validated(
        &self,
        src_ip: [u8; 16],
        valid: bool,
        algorithm: u8,
    ) -> Result<(), EbpfError> {
        if let Some(ref xdp) = self.xdp_manager {
            xdp.update_pos_header_map(src_ip, valid, algorithm)
                .map_err(|e| EbpfError::Xdp(e.to_string()))?;
            // Arm the per-source policy: authenticated peers require PoS.
            let policy = ValidationPolicy::for_privacy_tier(3);
            xdp.update_policy_for_source(src_ip, &policy)
                .map_err(|e| EbpfError::Xdp(e.to_string()))?;
        } else {
            tracing::debug!(
                "No XDP manager attached; peer PoS validation ({}) not synced to kernel",
                valid
            );
        }
        Ok(())
    }

    /// Set a routing rule for matrix topology forwarding.
    ///
    /// Stores the destination -> next-hop mapping so that `validate_packet()`
    /// can return `Forward` decisions when a packet's destination matches.
    /// In production with kernel-attach, this would also update a
    /// BPF_MAP_TYPE_HASH map for kernel-level forwarding.
    pub fn set_routing_rule(
        &self,
        dest: MatrixPosition,
        next_hop: MatrixPosition,
    ) -> Result<(), EbpfError> {
        let key = MatrixPositionKey::from(&dest);
        self.routing_rules.write().insert(key, next_hop);

        tracing::debug!(
            "Routing rule set: dest=({},{},{}) -> next_hop=({},{},{})",
            dest.x,
            dest.y,
            dest.z,
            next_hop.x,
            next_hop.y,
            next_hop.z
        );

        // P5 step 6: mirror the routing rule into the kernel `routing_map`
        // so the XDP_TX delegation branch can forward matching packets. The
        // key is the raw 12-byte matrix position (3x f32 LE), matching the
        // on-wire MATRIX extension header exactly. `egress_ifindex` is left
        // 0 here (skeleton) — the concrete next-hop ifindex is resolved by
        // the ShardLocationIndex feed (see `set_matrix_route_active`), and
        // the live cross-device rewrite is deferred to P8. No-op when the
        // XDP program is not attached.
        if let Some(ref xdp) = self.xdp_manager {
            let pos_bytes = matrix_position_to_wire_bytes(&dest);
            xdp.update_routing_map(pos_bytes, 0, true)
                .map_err(|e| EbpfError::Xdp(e.to_string()))?;
        }

        Ok(())
    }

    /// Activate (or deactivate) a kernel forwarding rule for a matrix
    /// position with a concrete egress interface.
    ///
    /// P5 step 6: this is the entry point the `ShardLocationIndex` feed
    /// uses to install next-hop forwarding — when the swarm provider index
    /// learns that shards for a destination live behind interface
    /// `egress_ifindex`, it activates the `routing_map` entry so the XDP
    /// program delegates matching traffic via XDP_TX. No-op (graceful) when
    /// the XDP program is not attached.
    pub fn set_matrix_route_active(
        &self,
        dest: MatrixPosition,
        egress_ifindex: u32,
        active: bool,
    ) -> Result<(), EbpfError> {
        if let Some(ref xdp) = self.xdp_manager {
            let pos_bytes = matrix_position_to_wire_bytes(&dest);
            xdp.update_routing_map(pos_bytes, egress_ifindex, active)
                .map_err(|e| EbpfError::Xdp(e.to_string()))?;
        }
        Ok(())
    }

    /// Register an asset hash for validation.
    ///
    /// Stores the hash -> shard metadata mapping for userspace validation.
    /// In production with kernel-attach, this would also insert into a BPF
    /// hash map so the XDP program can validate asset hashes at kernel level.
    pub fn register_asset_hash(
        &self,
        hash: ContentHash,
        metadata: ShardMetadata,
    ) -> Result<(), EbpfError> {
        self.asset_hashes.write().insert(hash.0, metadata.clone());

        tracing::debug!(
            "Asset hash registered: shard {}/{}",
            metadata.shard_index,
            metadata.shard_count
        );

        // P5 unification: mirror the userspace registration straight into
        // the kernel `asset_hash_map`, keyed by the SAME 32-byte content
        // hash the userspace gate uses. `registered=true` because this
        // asset is on the blockchain by the time it is registered here.
        // No-op (graceful) when the XDP program is not attached.
        if let Some(ref xdp) = self.xdp_manager {
            xdp.update_asset_hash_map(hash.0, metadata.shard_count, true)
                .map_err(|e| EbpfError::Xdp(e.to_string()))?;
        }

        Ok(())
    }

    /// Set PoS validation status for a CONTENT hash (userspace cache).
    ///
    /// This is the content-addressed userspace validation cache, keyed by
    /// the 32-byte BLAKE3 content hash. It is distinct from the kernel
    /// `pos_header_map`, which is keyed by the peer's 16-byte IPv6 SOURCE
    /// address — to mirror an authenticated peer into the kernel PoS gate,
    /// use [`Self::set_peer_pos_validated`] (source-keyed), not this method.
    pub fn set_pos_validation(&self, hash: ContentHash, valid: bool) -> Result<(), EbpfError> {
        self.pos_validations.write().insert(hash.0, valid);
        tracing::debug!(
            "PoS content-validation cached for {}: valid={}",
            hex::encode(&hash.0[..8]),
            valid
        );
        Ok(())
    }

    /// Set kernel-side PoS validation configuration.
    ///
    /// Configures the non-cryptographic structural checks that the XDP
    /// program applies at wire speed (algorithm validation, cache TTL).
    /// Full asymmetric crypto verification remains in userspace.
    ///
    /// Delegates to `XdpManager::set_kernel_pos_config()` when the XDP
    /// manager is attached.  Returns Ok if no XDP manager is present.
    pub fn set_kernel_pos_config(&mut self, config: &KernelPosConfig) -> Result<(), EbpfError> {
        if let Some(ref mut xdp) = self.xdp_manager {
            xdp.set_kernel_pos_config(config)
                .map_err(|e| EbpfError::Xdp(e.to_string()))?;
        } else {
            tracing::debug!(
                "No XDP manager attached; kernel PoS config not synced \
                 (ttl={}ns, enabled={})",
                config.validation_ttl_ns,
                config.enabled
            );
        }
        Ok(())
    }

    // -------------------------------------------------------------------
    // State accessors (routing rules, asset hashes, PoS validations)
    // -------------------------------------------------------------------

    /// Look up the next-hop for a destination matrix position.
    ///
    /// Returns `Some(next_hop)` if a routing rule exists for the
    /// discretized destination coordinates.
    pub fn get_routing_rule(&self, dest: &MatrixPosition) -> Option<MatrixPosition> {
        let key = MatrixPositionKey::from(dest);
        self.routing_rules.read().get(&key).copied()
    }

    /// Get the number of stored routing rules.
    pub fn routing_rule_count(&self) -> usize {
        self.routing_rules.read().len()
    }

    /// Look up shard metadata for a registered asset hash.
    pub fn get_asset_hash(&self, hash: &ContentHash) -> Option<ShardMetadata> {
        self.asset_hashes.read().get(&hash.0).cloned()
    }

    /// Get the number of registered asset hashes.
    pub fn asset_hash_count(&self) -> usize {
        self.asset_hashes.read().len()
    }

    /// Look up PoS validation status for a content hash.
    ///
    /// Returns `Some(true)` if validated, `Some(false)` if invalidated,
    /// `None` if not registered.
    pub fn get_pos_validation(&self, hash: &ContentHash) -> Option<bool> {
        self.pos_validations.read().get(&hash.0).copied()
    }

    /// Get the number of stored PoS validation entries.
    pub fn pos_validation_count(&self) -> usize {
        self.pos_validations.read().len()
    }
}
