// Copyright (C) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! HyperMesh eBPF Intelligence Layer
//!
//! THE single source of truth for all eBPF code in the HyperMesh workspace.
//! Every packet entering a HyperMesh node goes through this crate.
//!
//! Three execution paths:
//! 1. **Zero-copy transfer** (AF_XDP -> STOQ) via XDP_REDIRECT
//! 2. **Delegate** to another matrix node via XDP_TX/forward
//! 3. **Local execution** via XDP_PASS to userspace
//!
//! STOQ and blockmatrix are CONSUMERS of this crate, not implementors.
//!
//! ## Modules
//!
//! - `capabilities` - System capability detection (XDP, AF_XDP, kernel version)
//! - `xdp` - Unified XDP program management and the allowlist datapath
//! - `af_xdp` - AF_XDP zero-copy socket management
//! - `loader` - eBPF program compiler and kernel loader
//! - `hooks` - Validation hook traits for STOQ/blockmatrix to implement
//! - `policy_maps` - eBPF policy map management
//! - `validation` - signing-algorithm indicator constants
//! - `metrics` - Unified intelligence + transport metrics

pub mod af_xdp;
pub mod capabilities;
pub mod hooks;
pub mod hypermesh_headers;
pub mod loader;
pub mod metrics;
pub mod policy_maps;
pub mod queue_balancer;
pub mod validation;
pub mod xdp;

/// Re-export aya when kernel-attach is enabled, allowing downstream crates
/// to use the same aya version for BPF operations.
#[cfg(feature = "kernel-attach")]
pub use aya;

// Re-export key types for convenience
pub use af_xdp::{AfXdpManager, AfXdpSocket, AfXdpStats, RingConfig, UmemConfig};
pub use capabilities::{EbpfCapabilities, NicCapabilities};
pub use hooks::{
    CertificateValidator, ExtensionValidator, PacketValidator, PassThroughValidator,
    ValidationHooks,
};
pub use hypermesh_headers::{
    encode_pos_extension, AssetHashHeader, MatrixCoordinate, MatrixRoutingHeader,
    PrivacyTierHeader, ProofOfStateHeader, WireExtHeader, WirePosHeader, EXT_ASSET_HASH,
    EXT_MATRIX_ROUTING, EXT_PRIVACY_TIER, EXT_PROOF_OF_STATE, WIRE_HDR_ASSET, WIRE_HDR_MAGIC,
    WIRE_HDR_MATRIX, WIRE_HDR_POS, WIRE_HDR_POS_ALG_FALCON, WIRE_HDR_PRIVACY,
};
pub use loader::{EbpfLoader, ProgramType};
pub use metrics::{HyperMeshMetrics, HyperMeshMetricsCollector, TransportMetrics};
pub use policy_maps::{PolicyManager, ValidationPolicy};
pub use queue_balancer::{
    FlowHashBalancer, LeastLoadedBalancer, MultiQueueManager, PacketHint, QueueBalancer,
    QueueMetrics, RoundRobinBalancer,
};
pub use validation::{
    AssetHashValidator, FastValidationResult, ProofOfStateValidator, ALG_ECDSA, ALG_ED25519,
    ALG_FALCON_1024,
};
pub use xdp::{
    FilterAction, KernelPosConfig, OffloadPolicy, PacketDecision, XdpAttachMode, XdpFilterConfig,
    XdpKernelAttachment, XdpManager, XdpStats,
};

use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::Arc;

use hypermesh_lib::MatrixPosition;

mod rules;

// -----------------------------------------------------------------------
// Configuration
// -----------------------------------------------------------------------

/// Configuration for the HyperMesh eBPF subsystem
#[derive(Debug, Clone, Default)]
pub struct EbpfConfig {
    /// XDP filter configuration
    pub xdp_config: XdpFilterConfig,
    /// UMEM configuration for AF_XDP sockets
    pub umem_config: UmemConfig,
    /// Ring buffer configuration for AF_XDP sockets
    pub ring_config: RingConfig,
}

// -----------------------------------------------------------------------
// Error type
// -----------------------------------------------------------------------

/// eBPF subsystem error
#[derive(Debug, thiserror::Error)]
pub enum EbpfError {
    #[error("XDP error: {0}")]
    Xdp(String),
    #[error("AF_XDP error: {0}")]
    AfXdp(String),
    #[error("Policy error: {0}")]
    Policy(String),
    #[error("Loader error: {0}")]
    Loader(String),
    #[error("Capability error: {0}")]
    Capability(String),
    #[error(transparent)]
    Enforcement(#[from] xdp::EnforcementError),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

// -----------------------------------------------------------------------
// Shard metadata for asset hash registration
// -----------------------------------------------------------------------

/// Metadata for a registered shard
#[derive(Debug, Clone)]
pub struct ShardMetadata {
    /// Shard index within the asset
    pub shard_index: u32,
    /// Total shard count for this asset
    pub shard_count: u32,
    /// Matrix position where shard is stored
    pub position: MatrixPosition,
}

/// Discretized matrix position key for HashMap lookups.
///
/// Converts floating-point MatrixPosition coordinates to integer keys
/// by truncating to i64, enabling use as HashMap keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MatrixPositionKey(pub i64, pub i64, pub i64);

impl From<&MatrixPosition> for MatrixPositionKey {
    fn from(pos: &MatrixPosition) -> Self {
        Self(pos.x as i64, pos.y as i64, pos.z as i64)
    }
}

impl From<MatrixPosition> for MatrixPositionKey {
    fn from(pos: MatrixPosition) -> Self {
        Self::from(&pos)
    }
}

/// Encode a `MatrixPosition` as the raw 12-byte wire form (3x f32 LE) used
/// as the `routing_map` key and carried in the on-wire MATRIX extension
/// header. The f64 coordinates are narrowed to f32 to match the header
/// layout exactly (the kernel keys on these raw bytes to avoid float math).
pub fn matrix_position_to_wire_bytes(pos: &MatrixPosition) -> [u8; 12] {
    let mut buf = [0u8; 12];
    buf[0..4].copy_from_slice(&(pos.x as f32).to_le_bytes());
    buf[4..8].copy_from_slice(&(pos.y as f32).to_le_bytes());
    buf[8..12].copy_from_slice(&(pos.z as f32).to_le_bytes());
    buf
}

// -----------------------------------------------------------------------
// HyperMeshEbpf - the unified orchestrator
// -----------------------------------------------------------------------

/// HyperMesh eBPF orchestrator - the single entry point for all eBPF operations.
///
/// Combines XDP management, AF_XDP sockets, policy enforcement, validation,
/// and metrics collection into one unified interface.
///
/// STOQ calls `attach_xdp()`, `create_af_xdp_socket()` for transport.
/// BlockMatrix calls `set_privacy_tier()`, `register_asset_hash()` for policy.
/// Both call `metrics()` for observability.
pub struct HyperMeshEbpf {
    /// System capability detection
    caps: EbpfCapabilities,
    /// Unified XDP manager (packet filtering + validation)
    xdp_manager: Option<XdpManager>,
    /// AF_XDP socket manager (zero-copy)
    af_xdp_manager: AfXdpManager,
    /// Policy manager (shared with XDP manager)
    policy_manager: PolicyManager,
    /// Metrics collector (intelligence + transport)
    metrics_collector: HyperMeshMetricsCollector,
    /// Validation hooks (for STOQ/blockmatrix to register validators)
    validation_hooks: ValidationHooks,
    /// eBPF program loader
    loader: EbpfLoader,
    /// Routing rules: destination matrix position -> next-hop matrix position
    routing_rules: Arc<RwLock<HashMap<MatrixPositionKey, MatrixPosition>>>,
    /// Registered asset hashes with shard metadata
    asset_hashes: Arc<RwLock<HashMap<[u8; 32], ShardMetadata>>>,
    /// PoS validation status per content hash (true = valid)
    pos_validations: Arc<RwLock<HashMap<[u8; 32], bool>>>,
}

impl HyperMeshEbpf {
    /// Create a new HyperMesh eBPF orchestrator with default configuration
    pub fn new(config: EbpfConfig) -> Result<Self, EbpfError> {
        let caps = EbpfCapabilities::detect();
        let policy_manager = PolicyManager::new().map_err(|e| EbpfError::Policy(e.to_string()))?;

        let af_xdp_manager = AfXdpManager::with_config(config.umem_config, config.ring_config)
            .map_err(|e| EbpfError::AfXdp(e.to_string()))?;

        let metrics_collector = HyperMeshMetricsCollector::new().map_err(EbpfError::Other)?;

        let loader = EbpfLoader::new();

        tracing::info!(
            "HyperMesh eBPF initialized (XDP: {}, AF_XDP: {})",
            caps.xdp_available,
            caps.af_xdp_available
        );

        Ok(Self {
            caps,
            xdp_manager: None,
            af_xdp_manager,
            policy_manager,
            metrics_collector,
            validation_hooks: ValidationHooks::new(),
            loader,
            routing_rules: Arc::new(RwLock::new(HashMap::new())),
            asset_hashes: Arc::new(RwLock::new(HashMap::new())),
            pos_validations: Arc::new(RwLock::new(HashMap::new())),
        })
    }

    /// Get detected system capabilities
    pub fn capabilities(&self) -> &EbpfCapabilities {
        &self.caps
    }

    /// Detect NIC capabilities for an interface
    pub fn detect_nic_capabilities(&mut self, interface: &str) -> NicCapabilities {
        self.caps.detect_nic(interface);
        self.caps.nic_capabilities.clone().unwrap_or_default()
    }

    /// Set the hardware offload policy
    pub fn set_offload_policy(&mut self, policy: OffloadPolicy) {
        if let Some(ref mut xdp) = self.xdp_manager {
            xdp.set_offload_policy(policy);
        }
    }

    // -------------------------------------------------------------------
    // Packet processing (userspace §5.4 pre-validation companion)
    // -------------------------------------------------------------------

    /// Validate a packet and return a decision (three execution paths).
    ///
    /// Delegates to the `XdpManager` userspace validation path, which parses
    /// the HyperMesh extension header (now emitted by STOQ on the send path)
    /// and runs the structural four-proof / asset / matrix checks. Falls back
    /// to `Pass` when no XDP manager is attached.
    pub fn validate_packet(&self, packet: &[u8]) -> PacketDecision {
        if let Some(ref xdp) = self.xdp_manager {
            xdp.validate_packet(0, packet)
        } else {
            PacketDecision::Pass
        }
    }

    /// Validate a Proof of State extension header (userspace four-proof
    /// structural pre-validation). Records the outcome in metrics.
    pub fn validate_pos_header(&self, header: &ProofOfStateHeader) -> bool {
        if let Some(ref xdp) = self.xdp_manager {
            let valid = xdp.validate_proof_of_state(header);
            self.metrics_collector.record_pos_validation(valid);
            valid
        } else {
            let valid = header.validate_timestamps();
            self.metrics_collector.record_pos_validation(valid);
            valid
        }
    }

    /// Validate an asset hash extension header (structural shard-index check).
    pub fn validate_asset_hash(&self, header: &AssetHashHeader) -> bool {
        let valid = header.validate_shard_indices();
        self.metrics_collector.record_asset_validation(valid, false);
        valid
    }

    // -------------------------------------------------------------------
    // Transport (called by STOQ)
    // -------------------------------------------------------------------

    /// Attach XDP program to a network interface
    pub fn attach_xdp(&mut self, interface: &str) -> Result<(), EbpfError> {
        if let Some(xdp) = &mut self.xdp_manager {
            return xdp
                .attach(interface)
                .map_err(|e| EbpfError::Xdp(e.to_string()));
        }
        let mut xdp = XdpManager::new(self.policy_manager.clone())
            .map_err(|e| EbpfError::Xdp(e.to_string()))?;
        xdp.attach(interface)
            .map_err(|e| EbpfError::Xdp(e.to_string()))?;
        self.xdp_manager = Some(xdp);
        Ok(())
    }

    /// Detach XDP program
    pub fn detach_xdp(&mut self) -> Result<(), EbpfError> {
        if let Some(mut xdp) = self.xdp_manager.take() {
            xdp.detach_all()
                .map_err(|e| EbpfError::Xdp(e.to_string()))?;
            tracing::info!("HyperMesh XDP detached");
        }
        Ok(())
    }
    fn xdp_ref(&self) -> Result<&XdpManager, EbpfError> {
        let x = self.xdp_manager.as_ref();
        x.ok_or_else(|| EbpfError::Xdp("no XDP".into()))
    }
    pub fn attach_xdp_strict(
        &mut self,
        iface: &str,
        mode: XdpAttachMode,
        obj: &std::path::Path,
    ) -> Result<XdpKernelAttachment, EbpfError> {
        if let Some(x) = &mut self.xdp_manager {
            return Ok(x.attach_with_object_required(iface, mode, obj)?);
        }
        let mut x = XdpManager::new(self.policy_manager.clone())?;
        let att = x.attach_with_object_required(iface, mode, obj)?;
        self.xdp_manager = Some(x);
        Ok(att)
    }
    pub fn detach_xdp_interface(&mut self, iface: &str) -> Result<(), EbpfError> {
        if let Some(mut x) = self.xdp_manager.take() {
            let res = x.detach(iface);
            self.xdp_manager = x.has_attachments().then_some(x);
            res?;
        }
        Ok(())
    }
    pub fn xdp_kernel_attachment(&self) -> Option<XdpKernelAttachment> {
        self.xdp_manager.as_ref()?.kernel_attachment()
    }
    pub fn xdp_kernel_stats(&self) -> Result<XdpStats, EbpfError> {
        Ok(self.xdp_ref()?.read_kernel_stats()?)
    }
    pub fn xdp_connection_map_packets(&self, port: u16) -> Result<u64, EbpfError> {
        Ok(self.xdp_ref()?.read_connection_map_packets(port)?)
    }
    /// Binding admission lifecycle of the strict attachment: admit, replace, revoke, revoke a
    /// session, replenish bootstrap, account, verify. Each re-verifies the kernel attachment.
    pub fn xdp_binding_gate(&self) -> Result<&xdp::BindingGate, EbpfError> {
        use xdp::EnforcementError::{NotAttached, Unsupported};
        let off = if cfg!(feature = "kernel-attach") {
            NotAttached
        } else {
            Unsupported
        };
        Ok(self.xdp_manager.as_ref().ok_or(off)?.binding_gate())
    }

    /// Create an AF_XDP socket for zero-copy I/O on an interface
    pub fn create_af_xdp_socket(
        &mut self,
        interface: &str,
        queue_id: u32,
    ) -> Result<AfXdpSocket, EbpfError> {
        self.af_xdp_manager
            .create_socket(interface, queue_id)
            .map_err(|e| EbpfError::AfXdp(e.to_string()))
    }

    /// Create a multi-queue AF_XDP setup with load balancing.
    ///
    /// Allocates `queue_count` AF_XDP sockets on `interface` and wraps
    /// them in a [`MultiQueueManager`] that uses `balancer` to steer
    /// packets across queues.
    pub fn create_multi_queue(
        &mut self,
        interface: &str,
        queue_count: u32,
        balancer: Box<dyn QueueBalancer>,
    ) -> Result<MultiQueueManager, EbpfError> {
        MultiQueueManager::new(&mut self.af_xdp_manager, balancer, interface, queue_count)
            .map_err(|e| EbpfError::AfXdp(e.to_string()))
    }

    // -------------------------------------------------------------------
    // Hooks
    // -------------------------------------------------------------------

    /// Register validation hooks (called by STOQ/blockmatrix at startup)
    pub fn set_validation_hooks(&mut self, hooks: ValidationHooks) {
        self.validation_hooks = hooks;
    }

    /// Get reference to validation hooks
    pub fn validation_hooks(&self) -> &ValidationHooks {
        &self.validation_hooks
    }

    // -------------------------------------------------------------------
    // Metrics
    // -------------------------------------------------------------------

    /// Get the metrics collector reference
    pub fn metrics(&self) -> &HyperMeshMetricsCollector {
        &self.metrics_collector
    }

    /// Collect a snapshot of all metrics
    pub fn collect_metrics(&self) -> HyperMeshMetrics {
        self.metrics_collector.collect()
    }

    // -------------------------------------------------------------------
    // Loader
    // -------------------------------------------------------------------

    /// Get mutable reference to the eBPF program loader
    pub fn loader_mut(&mut self) -> &mut EbpfLoader {
        &mut self.loader
    }

    /// Get policy manager reference
    pub fn policy_manager(&self) -> &PolicyManager {
        &self.policy_manager
    }

    /// Get mutable policy manager
    pub fn policy_manager_mut(&mut self) -> &mut PolicyManager {
        &mut self.policy_manager
    }
}

impl Default for HyperMeshEbpf {
    fn default() -> Self {
        Self::new(EbpfConfig::default()).expect("ebpf: failed to create default HyperMeshEbpf")
    }
}

impl Drop for HyperMeshEbpf {
    fn drop(&mut self) {
        let _ = self.detach_xdp();
    }
}

#[cfg(test)]
#[path = "tests/lib.rs"]
mod tests;
