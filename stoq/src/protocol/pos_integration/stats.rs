// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Counts of what was checked.

use hypermesh_lib::PrivacyMode;
use std::time::SystemTime;

/// Connection statistics
#[derive(Debug, Clone)]
pub struct ConnectionStats {
    pub connection_id: String,
    pub privacy_tier: PrivacyMode,
    pub established_at: SystemTime,
    pub last_activity: SystemTime,
    pub packet_count: u64,
    pub has_pos_token: bool,
}

/// Integration statistics
#[derive(Debug, Clone, Default)]
pub struct IntegrationStats {
    pub total_connections: usize,
    pub anonymous_connections: usize,
    pub private_connections: usize,
    pub public_connections: usize,
    pub cached_assets: usize,
    pub registered_shards: usize,
    pub pos_validations: u64,
    pub pos_cache_hits: u64,
    pub pos_failures: u64,
}
