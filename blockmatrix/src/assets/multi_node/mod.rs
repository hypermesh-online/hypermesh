// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Membership of several networks, and lending resources between nodes. Neither is connected yet.

#[cfg(feature = "multi-node")]
use serde::{Deserialize, Serialize};

pub mod network_membership;
#[cfg(feature = "multi-node")]
pub mod resource_sharing;

pub use crate::transport::PeerIdentity;

#[cfg(feature = "multi-node")]
/// Resource amount specification
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ResourceAmount {
    /// CPU cores
    CpuCores(u32),
    /// Memory in bytes
    MemoryBytes(u64),
    /// GPU compute units
    GpuUnits(u32),
    /// Storage in bytes
    StorageBytes(u64),
    /// Network bandwidth in Mbps
    BandwidthMbps(u64),
}

#[cfg(feature = "multi-node")]
/// Service level agreement for resource sharing
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServiceLevelAgreement {
    /// Minimum uptime percentage (e.g., 99.9)
    pub uptime_guarantee: f32,
    /// Maximum latency in milliseconds
    pub max_latency_ms: u32,
    /// Minimum bandwidth in Mbps
    pub min_bandwidth_mbps: u64,
    /// Data locality requirements
    pub data_locality: DataLocalityRequirement,
    /// Penalty for SLA violation
    pub penalty_rate: f64,
}

#[cfg(feature = "multi-node")]
/// Data locality requirements
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum DataLocalityRequirement {
    /// No specific requirement
    None,
    /// Same data center
    SameDataCenter,
    /// Same geographic region
    SameRegion,
    /// Same country
    SameCountry,
    /// Specific geographic coordinates
    Geographic {
        latitude: f64,
        longitude: f64,
        radius_km: f64,
    },
}
