// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! HyperMesh Platform - User-facing platform for distributed computing
//!
//! This module provides the complete user experience for participating in
//! the HyperMesh distributed computing network, including hardware contribution,
//! resource sharing, and earnings management.

pub mod user_contribution;

pub use user_contribution::{ContributionId, ContributionSession, SharingPreferences, UserId};

/// Platform-wide configuration and constants
pub mod config {
    use std::time::Duration;

    /// Maximum number of concurrent contribution sessions per user
    pub const MAX_CONCURRENT_SESSIONS: u32 = 10;

    /// Default session timeout
    pub const DEFAULT_SESSION_TIMEOUT: Duration = Duration::from_secs(86400); // 24 hours

    /// Default hardware verification timeout
    pub const HARDWARE_VERIFICATION_TIMEOUT: Duration = Duration::from_secs(3600); // 1 hour

    /// Platform version
    pub const PLATFORM_VERSION: &str = "1.0.0";
}
