// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The state an asset is in.

use serde::{Deserialize, Serialize};
use std::fmt;

// ---------------------------------------------------------------------------
// Pillar 2: BaseState + AssetStatus trait
// ---------------------------------------------------------------------------

/// Infrastructure lifecycle state. Every domain-specific state maps down to one of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BaseState {
    /// Ready for allocation.
    Available,
    /// Reserved but not yet actively used.
    Allocated,
    /// Actively serving workload.
    InUse,
    /// Temporarily paused (can resume without maintenance).
    Suspended,
    /// Under repair or upgrade.
    Maintenance,
    /// Irrecoverable error state.
    Failed,
}

impl BaseState {
    /// Whether the asset is in a working state (Available, Allocated, or InUse).
    pub fn is_operational(&self) -> bool {
        matches!(self, Self::Available | Self::Allocated | Self::InUse)
    }

    /// Whether the asset is actively serving workload.
    pub fn is_active(&self) -> bool {
        matches!(self, Self::InUse)
    }

    /// Whether the asset is ready for new allocation.
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }

    /// Scheduling priority (higher = more preferred for work).
    ///
    /// Failed=0, Maintenance=1, Suspended=2, Available=3, Allocated=4, InUse=5.
    pub fn priority(&self) -> u8 {
        match self {
            Self::Failed => 0,
            Self::Maintenance => 1,
            Self::Suspended => 2,
            Self::Available => 3,
            Self::Allocated => 4,
            Self::InUse => 5,
        }
    }

    /// Human-readable description of this state.
    pub fn description(&self) -> &'static str {
        match self {
            Self::Available => "Ready for allocation",
            Self::Allocated => "Reserved but not yet active",
            Self::InUse => "Actively serving workload",
            Self::Suspended => "Temporarily paused",
            Self::Maintenance => "Under repair or upgrade",
            Self::Failed => "Irrecoverable error state",
        }
    }
}

impl fmt::Display for BaseState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Available => "Available",
            Self::Allocated => "Allocated",
            Self::InUse => "InUse",
            Self::Suspended => "Suspended",
            Self::Maintenance => "Maintenance",
            Self::Failed => "Failed",
        };
        f.write_str(label)
    }
}
