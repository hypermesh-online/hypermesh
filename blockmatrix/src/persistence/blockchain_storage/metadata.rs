// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Blockchain metadata and query parameter types.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::super::{PersistenceError, PersistenceResult};

/// Format of everything in a node's data folder: chain, received chains, shard maps, grants, keys,
/// messages. Raise it with any change that an earlier version would misread, and convert or refuse
/// the format before it in [`ChainMetadata::check_format`].
pub const DATA_FORMAT: u32 = 1;

/// Blockchain metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainMetadata {
    /// Format of the data folder; 0 where it was not written down yet.
    #[serde(default)]
    pub format: u32,
    /// Genesis block hash
    pub genesis_hash: String,
    /// Current chain height
    pub chain_height: u64,
    /// Last block hash
    pub last_block_hash: String,
    /// Total blocks
    pub total_blocks: u64,
    /// Creation timestamp
    pub created_at: chrono::DateTime<chrono::Utc>,
    /// Last modified
    pub last_modified: chrono::DateTime<chrono::Utc>,
}

impl ChainMetadata {
    /// Refuses data that this version would misread. Nothing in `folder` is touched.
    pub(super) fn check_format(&self, folder: &Path) -> PersistenceResult<()> {
        let by = match self.format {
            DATA_FORMAT => return Ok(()),
            0 => "an alpha version".to_string(),
            newer => format!("a newer version, in data format {newer}"),
        };
        Err(PersistenceError::Format(format!(
            "{} was written by {by}; this version of HyperMesh reads data format {DATA_FORMAT}. \
             Start the version that wrote it, or move the data folder away to begin anew",
            folder.display()
        )))
    }
}

/// Block query parameters
#[derive(Debug, Clone)]
pub enum BlockQuery {
    /// Query by index
    ByIndex(u64),
    /// Query by hash
    ByHash(String),
    /// Query range of indices
    Range(u64, u64),
    /// Get last N blocks
    Last(u64),
}
