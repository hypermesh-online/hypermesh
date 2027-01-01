// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What a recovery found and did.

use serde::{Deserialize, Serialize};

/// Recovery status
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum RecoveryStatus {
    /// Recovery not needed
    NotNeeded,
    /// Recovery in progress
    InProgress,
    /// Recovery completed successfully
    Completed,
    /// Recovery partially successful
    Partial,
    /// Recovery failed
    Failed,
}

/// Recovery report
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryReport {
    /// Recovery status
    pub status: RecoveryStatus,
    /// Start time
    pub start_time: chrono::DateTime<chrono::Utc>,
    /// End time
    pub end_time: Option<chrono::DateTime<chrono::Utc>>,
    /// Components recovered
    pub recovered_components: Vec<String>,
    /// Components failed
    pub failed_components: Vec<String>,
    /// Data statistics
    pub stats: RecoveryStats,
    /// Error messages
    pub errors: Vec<String>,
    /// Warnings
    pub warnings: Vec<String>,
}

impl Default for RecoveryReport {
    fn default() -> Self {
        Self::new()
    }
}

impl RecoveryReport {
    /// Create new recovery report
    pub fn new() -> Self {
        Self {
            status: RecoveryStatus::InProgress,
            start_time: chrono::Utc::now(),
            end_time: None,
            recovered_components: Vec::new(),
            failed_components: Vec::new(),
            stats: RecoveryStats::default(),
            errors: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// Mark component as recovered
    pub fn mark_recovered(&mut self, component: String) {
        self.recovered_components.push(component);
    }

    /// Mark component as failed
    pub fn mark_failed(&mut self, component: String, error: String) {
        self.failed_components.push(component.clone());
        self.errors.push(format!("{component}: {error}"));
    }

    /// Add warning
    pub fn add_warning(&mut self, warning: String) {
        self.warnings.push(warning);
    }

    /// Finalize report
    pub fn finalize(&mut self, status: RecoveryStatus) {
        self.status = status;
        self.end_time = Some(chrono::Utc::now());
    }

    /// Get duration
    pub fn duration(&self) -> Option<chrono::Duration> {
        self.end_time.map(|end| end - self.start_time)
    }
}

/// Recovery statistics
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RecoveryStats {
    /// Blocks recovered
    pub blocks_recovered: u64,
    /// Matrix states recovered
    pub states_recovered: u32,
    /// Topology nodes recovered
    pub nodes_recovered: u32,
    /// Snapshots validated
    pub snapshots_validated: u32,
    /// WAL entries replayed
    pub wal_entries_replayed: u32,
    /// Corrupted data found
    pub corrupted_items: u32,
    /// Data size recovered (bytes)
    pub data_size_recovered: u64,
}
