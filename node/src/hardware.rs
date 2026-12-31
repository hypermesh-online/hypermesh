// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Hardware assessment and genesis asset registration for R1/R10 compliance.

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::path::Path;
use tracing::{info, warn};

use blockmatrix::assets::core::{
    AssetCategory, AssetData, AssetRegistration, BaseSystemType, NetworkScope, NodeFingerprint,
};
use blockmatrix::blockchain::block::{BlockAssetEntry, StoragePointer};
use blockmatrix::create_os_abstraction;
use blockmatrix::matrix::coordinate::MatrixCoordinate;
use blockmatrix::os_integration::{self, CpuInfo, GpuInfo, MemoryInfo, NicInfo, StorageInfo};
use blockmatrix::proof_of_state::genesis_proof::{
    generate_genesis_proof, GenesisEpoch, HardwareAssessment,
};
use blockmatrix::StateProof;
use hypermesh_lib::{
    CpuCapabilities, GpuCapabilities, MemoryCapabilities, NetworkCapabilities, StorageCapabilities,
    StorageType, SystemAssetKind,
};

/// One piece of this machine, as a value of its system type.
pub(crate) struct HardwareAsset {
    kind: SystemAssetKind,
    payload: Value,
}

impl HardwareAsset {
    /// The type that `payload` is a value of.
    pub(crate) fn type_name(&self) -> &'static str {
        self.kind.type_name()
    }

    pub(crate) fn payload(&self) -> &Value {
        &self.payload
    }

    /// The chain entry for it. It holds the payload itself and describes this
    /// machine, so peers are never shown it.
    pub(crate) fn entry(&self, proof: &StateProof) -> BlockAssetEntry {
        let path = self.payload.to_string();
        let category = AssetCategory::BaseSystem(match self.kind {
            SystemAssetKind::Gpu => BaseSystemType::Gpu,
            SystemAssetKind::Memory => BaseSystemType::Memory,
            SystemAssetKind::Storage => BaseSystemType::Storage,
            SystemAssetKind::Network => BaseSystemType::Network,
            _ => BaseSystemType::Cpu,
        });
        let data = AssetData {
            config: self.type_name().as_bytes().to_vec(),
            definition: path.as_bytes().to_vec(),
            metadata: Vec::new(),
        };
        let registration =
            AssetRegistration::from_asset_data(&data, NetworkScope::Global, category);
        let asset = registration.content_hash;
        BlockAssetEntry::new_bound(asset, proof, StoragePointer::Local { path }, registration)
    }
}

/// Assess this machine's hardware (R1: assessed, not self-reported). The
/// storage that `data_dir` is on comes first among the disks.
pub(crate) fn assess_hardware_assets(data_dir: &Path) -> Result<Vec<HardwareAsset>> {
    let os = create_os_abstraction().context("failed to create OS abstraction")?;
    let os = os.as_ref();
    let mut found = Vec::new();
    found.extend(warn_if_missing("CPU", os.detect_cpu()).map(|cpu| cpu_asset(&cpu)));
    found.extend(warn_if_missing("memory", os.detect_memory()).map(|memory| memory_asset(&memory)));
    let own = os.storage_of(data_dir);
    let mut others = warn_if_missing("storage", os.detect_storage()).unwrap_or_default();
    others.retain(|disk| own.as_ref().is_none_or(|own| disk.device != own.device));
    found.extend(own.iter().chain(&others).map(storage_asset));
    found.push(network_asset(os.primary_nic()));
    let gpus = warn_if_missing("GPU", os.detect_gpu()).unwrap_or_default();
    found.extend(gpus.iter().map(gpu_asset));
    for asset in &found {
        info!("Hardware: {} {}", asset.type_name(), asset.payload);
    }
    Ok(found)
}

fn warn_if_missing<T, E: std::fmt::Display>(what: &str, detected: Result<T, E>) -> Option<T> {
    detected
        .inspect_err(|e| warn!("{what} not detected: {e}"))
        .ok()
}

/// A payload: the fields its type requires, what else is known, and which of
/// the required ones are 0 only because nothing measured them.
fn asset(
    kind: SystemAssetKind,
    capabilities: impl Serialize,
    also_known: Value,
    not_measured: &[&str],
) -> HardwareAsset {
    let mut payload = json!(capabilities);
    if let (Value::Object(payload), Value::Object(also_known)) = (&mut payload, also_known) {
        payload.extend(also_known);
        if !not_measured.is_empty() {
            payload.insert("not_measured".into(), json!(not_measured));
        }
    }
    HardwareAsset { kind, payload }
}

fn cpu_asset(cpu: &CpuInfo) -> HardwareAsset {
    let clock_mhz = cpu.frequency_mhz.and_then(|mhz| u32::try_from(mhz).ok());
    let capabilities = CpuCapabilities {
        core_count: num_cpus::get_physical() as u32,
        clock_mhz: clock_mhz.unwrap_or(0),
        architecture: cpu.architecture.clone(),
    };
    let also_known = json!({
        "model": cpu.model,
        "vendor": cpu.vendor,
        "logical_cores": cpu.cores,
    });
    let not_measured: &[_] = if clock_mhz.is_none() {
        &["clock_mhz"]
    } else {
        &[]
    };
    asset(SystemAssetKind::Cpu, capabilities, also_known, not_measured)
}

fn memory_asset(memory: &MemoryInfo) -> HardwareAsset {
    let capabilities = MemoryCapabilities {
        total_bytes: memory.total_bytes,
        available_bytes: memory.available_bytes,
    };
    asset(SystemAssetKind::Memory, capabilities, json!({}), &[])
}

fn storage_asset(disk: &StorageInfo) -> HardwareAsset {
    let capabilities = StorageCapabilities {
        total_bytes: disk.total_bytes,
        storage_type: match disk.storage_type {
            os_integration::StorageType::HDD => StorageType::Hdd,
            os_integration::StorageType::SSD => StorageType::Ssd,
            os_integration::StorageType::NVMe => StorageType::Nvme,
            _ => StorageType::Unknown,
        },
        read_speed_bps: 0,
        write_speed_bps: 0,
    };
    let also_known = json!({
        "device": disk.device,
        "mount_point": disk.mount_point,
        "filesystem": disk.filesystem,
        "available_bytes": disk.available_bytes,
    });
    let not_measured = ["read_speed_bps", "write_speed_bps"];
    asset(
        SystemAssetKind::Storage,
        capabilities,
        also_known,
        &not_measured,
    )
}

/// The primary interface (not loopback, link up). Its MAC address is part of
/// what tells this device from another.
fn network_asset(nic: Option<NicInfo>) -> HardwareAsset {
    let capabilities = NetworkCapabilities {
        bandwidth_bps: 0,
        latency_us: 0,
        ipv6_native: std::net::UdpSocket::bind("[::]:0").is_ok(),
    };
    let also_known = match nic {
        Some(nic) => json!({"interface": nic.name, "mac": nic.mac, "carrier": nic.carrier}),
        None => json!({"interface": null}),
    };
    let not_measured = ["bandwidth_bps", "latency_us"];
    asset(
        SystemAssetKind::Network,
        capabilities,
        also_known,
        &not_measured,
    )
}

fn gpu_asset(gpu: &GpuInfo) -> HardwareAsset {
    let capabilities = GpuCapabilities {
        model: gpu.model.clone(),
        vram_bytes: gpu.memory_bytes.unwrap_or(0),
        compute_units: 0,
    };
    let also_known = json!({
        "vendor": gpu.vendor,
        "gpu_type": format!("{:?}", gpu.gpu_type),
        "capabilities": gpu.capabilities,
        "pci_address": gpu.pci_address,
    });
    let not_measured: &[_] = match gpu.memory_bytes {
        Some(_) => &["compute_units"],
        None => &["compute_units", "vram_bytes"],
    };
    asset(SystemAssetKind::Gpu, capabilities, also_known, not_measured)
}

/// Build a StateProof for hardware asset registration using real OS data.
///
/// Per R1: hardware assessed, not self-reported.
/// Per R2: four proofs from actual hardware measurements.
///
/// `node_id` should be the canonical device node ID (`BLAKE3(falcon_pubkey)`)
/// so the collapsed identity flows into all four proofs. The device
/// fingerprint is captured from the OS and folded into every proof
/// (device-auth invariant).
/// S3.0/B2 note: this is the block-1 hardware-REGISTRATION proof, not the
/// genesis proof, so it takes a LIVE epoch (`GenesisEpoch::now()`) — one
/// explicit clock read at the call site, replacing the reads that used to be
/// hidden inside the four proof constructors. It is stamped when the
/// registration happens, which is what a runtime claim should assert.
pub fn build_hardware_state_proof(node_id: &str, coordinate: MatrixCoordinate) -> StateProof {
    let epoch = GenesisEpoch::now();
    match create_os_abstraction() {
        Ok(os) => {
            let hw = HardwareAssessment::from_os(os.as_ref(), node_id, coordinate);
            generate_genesis_proof(&hw, epoch)
        }
        Err(e) => {
            warn!("OS abstraction unavailable ({e}), using fallback hardware values");
            let device_fingerprint =
                blockmatrix::os_integration::DeviceFingerprint::compose(Default::default());
            let hw = HardwareAssessment {
                cpu_cores: num_cpus::get() as u32,
                cpu_mhz: 1000,
                memory_bytes: 4 * 1024 * 1024 * 1024,
                storage_bytes: 50 * 1024 * 1024 * 1024,
                storage_available_bytes: 25 * 1024 * 1024 * 1024,
                node_id: node_id.to_string(),
                coordinate,
                device_fingerprint,
                disk_serial: None,
            };
            generate_genesis_proof(&hw, epoch)
        }
    }
}

/// Build an `AssetRegistration` for the node's FALCON-1024 + Kyber-1024 identity, with the
/// commitment to its recovery secret.
pub fn build_identity_asset_registration(
    identity: &blockmatrix::identity::FalconIdentity,
    recovery_commitment: [u8; 32],
) -> AssetRegistration {
    let asset_data = AssetData {
        config: recovery_commitment.to_vec(),
        // The first, which stays when the key is changed: the asset is addressed by all of this.
        definition: hypermesh_lib::sign::first_key(&identity.public_key).to_vec(),
        metadata: identity.kyber_public_key.clone(),
    };
    // D5 Part 2: the node's identity is a first-class asset chain scoped to the
    // node itself (`Private(NodeFingerprint)`) — key rotations extend THIS
    // lineage. The fingerprint is the same value as `identity.node_id`.
    let fingerprint =
        NodeFingerprint::from(hypermesh_lib::NodeId::from_public_key(&identity.public_key));
    AssetRegistration::from_asset_data(
        &asset_data,
        NetworkScope::Private(fingerprint),
        AssetCategory::BaseSystem(BaseSystemType::Identity),
    )
}
