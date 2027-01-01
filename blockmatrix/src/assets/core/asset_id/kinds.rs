// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What an asset can be.

use blake3;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Asset category for security boundary enforcement
#[derive(Clone, Debug, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub enum AssetCategory {
    /// Base system assets required for HyperMesh operation
    BaseSystem(BaseSystemType),
    /// Application-specific assets
    Application(ApplicationDomain),
}

impl AssetCategory {
    fn of_domain(name: &str) -> Self {
        Self::Application(ApplicationDomain {
            domain_name: name.to_string(),
            domain_hash: *blake3::hash(name.as_bytes()).as_bytes(),
        })
    }

    /// The category of an asset that defines a type.
    pub fn type_definition() -> Self {
        Self::of_domain(TYPE_DEFINITION_DOMAIN)
    }

    /// Whether assets of this category define types.
    pub fn is_type_definition(&self) -> bool {
        *self == Self::type_definition()
    }

    /// The category of an asset that lists the versions of a package.
    pub fn package() -> Self {
        Self::of_domain(PACKAGE_DOMAIN)
    }

    /// Whether assets of this category list the versions of a package.
    pub fn is_package(&self) -> bool {
        *self == Self::package()
    }

    /// The category of an asset that holds the steps of an exchange. It stays on its node.
    pub fn exchange() -> Self {
        Self::of_domain(EXCHANGE_DOMAIN)
    }

    /// The category of an asset that lists published prices.
    pub fn price() -> Self {
        Self::of_domain(PRICE_DOMAIN)
    }
}

/// The domains of what Catalog writes: assets that define types, and packages.
pub(super) const TYPE_DEFINITION_DOMAIN: &str = "catalog.type";

pub(super) const PACKAGE_DOMAIN: &str = "catalog.package";

/// Those of what Caesar writes: exchanges, and prices for everybody to see.
pub(super) const EXCHANGE_DOMAIN: &str = "caesar.exchange";

pub(super) const PRICE_DOMAIN: &str = "caesar.price";

/// Base system asset types
#[derive(Clone, Debug, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub enum BaseSystemType {
    Cpu,
    Gpu,
    Memory,
    Storage,
    Network,
    Container,
    Economic,
    Blockchain,
    Dns,
    /// Mesh relay bandwidth as a first-class asset (R10)
    Transmission,
    Dashboard,
    /// FALCON-1024 node identity keypair (R1/R10)
    Identity,
    /// Key rotation event recorded on-chain (§6.2.2)
    KeyRotation,
    /// Share invitation registered on-chain
    Invitation,
    /// Direct message registered on-chain
    Message,
}

impl From<hypermesh_lib::SystemAssetKind> for BaseSystemType {
    fn from(sak: hypermesh_lib::SystemAssetKind) -> Self {
        match sak {
            hypermesh_lib::SystemAssetKind::Cpu => Self::Cpu,
            hypermesh_lib::SystemAssetKind::Gpu => Self::Gpu,
            hypermesh_lib::SystemAssetKind::Memory => Self::Memory,
            hypermesh_lib::SystemAssetKind::Storage => Self::Storage,
            hypermesh_lib::SystemAssetKind::Network => Self::Network,
            hypermesh_lib::SystemAssetKind::Container => Self::Container,
            hypermesh_lib::SystemAssetKind::Economic => Self::Economic,
            hypermesh_lib::SystemAssetKind::Blockchain => Self::Blockchain,
            hypermesh_lib::SystemAssetKind::Dns => Self::Dns,
            hypermesh_lib::SystemAssetKind::Transmission => Self::Transmission,
            hypermesh_lib::SystemAssetKind::Dashboard => Self::Dashboard,
            hypermesh_lib::SystemAssetKind::Identity => Self::Identity,
            hypermesh_lib::SystemAssetKind::KeyRotation => Self::KeyRotation,
            hypermesh_lib::SystemAssetKind::Invitation => Self::Invitation,
            hypermesh_lib::SystemAssetKind::Message => Self::Message,
        }
    }
}

/// Application domain for user assets
#[derive(Clone, Debug, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct ApplicationDomain {
    pub domain_name: String,
    pub domain_hash: [u8; 32],
}

/// Universal asset type enumeration
#[derive(Clone, Debug, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub enum AssetType {
    /// CPU cores and processing units
    Cpu,
    /// GPU compute units and memory
    Gpu,
    /// RAM and memory allocation
    Memory,
    /// Storage devices and capacity
    Storage,
    /// Network interfaces and bandwidth
    Network,
    /// Container instances and services
    Container,
    /// Economic system assets (design target: Caesar EVP bridge carrier wave assets, value packets, and gateway liquidity pools)
    Economic,
    /// Blockchain state and chain data
    Blockchain,
    /// DNS name registration assets
    Dns,
    /// Mesh relay bandwidth as a first-class asset (R10)
    Transmission,
    Dashboard,
    /// FALCON-1024 node identity keypair (R1/R10)
    Identity,
    /// Key rotation event recorded on-chain (§6.2.2)
    KeyRotation,
    /// Share invitation registered on-chain
    Invitation,
    /// Direct message registered on-chain
    Message,
}

impl AssetType {
    /// Get asset type identifier for hashing
    pub fn type_id(&self) -> u8 {
        match self {
            AssetType::Cpu => 0,
            AssetType::Gpu => 1,
            AssetType::Memory => 2,
            AssetType::Storage => 3,
            AssetType::Network => 4,
            AssetType::Container => 5,
            AssetType::Economic => 6,
            AssetType::Blockchain => 7,
            AssetType::Dns => 8,
            AssetType::Transmission => 9,
            AssetType::Dashboard => 10,
            AssetType::Identity => 11,
            AssetType::KeyRotation => 12,
            AssetType::Invitation => 13,
            AssetType::Message => 14,
        }
    }

    /// Get human-readable asset type name
    pub fn type_name(&self) -> &'static str {
        match self {
            AssetType::Cpu => "CPU",
            AssetType::Gpu => "GPU",
            AssetType::Memory => "Memory",
            AssetType::Storage => "Storage",
            AssetType::Network => "Network",
            AssetType::Container => "Container",
            AssetType::Economic => "Economic",
            AssetType::Blockchain => "Blockchain",
            AssetType::Dns => "Dns",
            AssetType::Transmission => "Transmission",
            AssetType::Dashboard => "Dashboard",
            AssetType::Identity => "Identity",
            AssetType::KeyRotation => "KeyRotation",
            AssetType::Invitation => "Invitation",
            AssetType::Message => "Message",
        }
    }
}

impl fmt::Display for AssetType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.type_name())
    }
}

impl From<hypermesh_lib::SystemAssetKind> for AssetType {
    fn from(sak: hypermesh_lib::SystemAssetKind) -> Self {
        match sak {
            hypermesh_lib::SystemAssetKind::Cpu => Self::Cpu,
            hypermesh_lib::SystemAssetKind::Gpu => Self::Gpu,
            hypermesh_lib::SystemAssetKind::Memory => Self::Memory,
            hypermesh_lib::SystemAssetKind::Storage => Self::Storage,
            hypermesh_lib::SystemAssetKind::Network => Self::Network,
            hypermesh_lib::SystemAssetKind::Container => Self::Container,
            hypermesh_lib::SystemAssetKind::Economic => Self::Economic,
            hypermesh_lib::SystemAssetKind::Blockchain => Self::Blockchain,
            hypermesh_lib::SystemAssetKind::Dns => Self::Dns,
            hypermesh_lib::SystemAssetKind::Transmission => Self::Transmission,
            hypermesh_lib::SystemAssetKind::Dashboard => Self::Dashboard,
            hypermesh_lib::SystemAssetKind::Identity => Self::Identity,
            hypermesh_lib::SystemAssetKind::KeyRotation => Self::KeyRotation,
            hypermesh_lib::SystemAssetKind::Invitation => Self::Invitation,
            hypermesh_lib::SystemAssetKind::Message => Self::Message,
        }
    }
}

// --- From impls between blockmatrix and lib types ---

impl From<AssetType> for hypermesh_lib::SystemAssetKind {
    fn from(at: AssetType) -> Self {
        match at {
            AssetType::Cpu => Self::Cpu,
            AssetType::Gpu => Self::Gpu,
            AssetType::Memory => Self::Memory,
            AssetType::Storage => Self::Storage,
            AssetType::Network => Self::Network,
            AssetType::Container => Self::Container,
            AssetType::Economic => Self::Economic,
            AssetType::Blockchain => Self::Blockchain,
            AssetType::Dns => Self::Dns,
            AssetType::Transmission => Self::Transmission,
            AssetType::Dashboard => Self::Dashboard,
            AssetType::Identity => Self::Identity,
            AssetType::KeyRotation => Self::KeyRotation,
            AssetType::Invitation => Self::Invitation,
            AssetType::Message => Self::Message,
        }
    }
}

impl From<BaseSystemType> for hypermesh_lib::SystemAssetKind {
    fn from(bst: BaseSystemType) -> Self {
        match bst {
            BaseSystemType::Cpu => Self::Cpu,
            BaseSystemType::Gpu => Self::Gpu,
            BaseSystemType::Memory => Self::Memory,
            BaseSystemType::Storage => Self::Storage,
            BaseSystemType::Network => Self::Network,
            BaseSystemType::Container => Self::Container,
            BaseSystemType::Economic => Self::Economic,
            BaseSystemType::Blockchain => Self::Blockchain,
            BaseSystemType::Dns => Self::Dns,
            BaseSystemType::Transmission => Self::Transmission,
            BaseSystemType::Dashboard => Self::Dashboard,
            BaseSystemType::Identity => Self::Identity,
            BaseSystemType::KeyRotation => Self::KeyRotation,
            BaseSystemType::Invitation => Self::Invitation,
            BaseSystemType::Message => Self::Message,
        }
    }
}
