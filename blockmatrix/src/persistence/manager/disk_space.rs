// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! How much is stored, and whether there is room.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tracing::{error, warn};

use super::PersistenceManager;
use crate::persistence::{PersistenceError, PersistenceResult};

/// Storage statistics
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StorageStats {
    /// Total disk space used (bytes)
    pub total_used: u64,
    /// Matrix state size
    pub matrix_size: u64,
    /// Blockchain size
    pub blockchain_size: u64,
    /// Topology backup size
    pub topology_size: u64,
    /// Snapshot total size
    pub snapshot_size: u64,
    /// Available disk space
    pub disk_available: u64,
    /// Number of blocks stored
    pub block_count: u64,
    /// Number of snapshots
    pub snapshot_count: u32,
    /// Number of backups
    pub backup_count: u32,
}

impl PersistenceManager {
    /// Update storage statistics
    pub async fn update_stats(&self) -> PersistenceResult<()> {
        let mut stats = StorageStats::default();

        // Calculate directory sizes
        let node_dir = self.get_storage_dir().join(&self.node_id);

        if node_dir.exists() {
            stats.total_used = self.calculate_dir_size(&node_dir)?;

            let matrix_dir = node_dir.join("matrix");
            if matrix_dir.exists() {
                stats.matrix_size = self.calculate_dir_size(&matrix_dir)?;
            }

            let blockchain_dir = node_dir.join("blockchain");
            if blockchain_dir.exists() {
                stats.blockchain_size = self.calculate_dir_size(&blockchain_dir)?;
            }

            let topology_dir = node_dir.join("topology");
            if topology_dir.exists() {
                stats.topology_size = self.calculate_dir_size(&topology_dir)?;
            }

            let snapshot_dir = node_dir.join("snapshots");
            if snapshot_dir.exists() {
                stats.snapshot_size = self.calculate_dir_size(&snapshot_dir)?;
            }
        }

        // Get disk space
        stats.disk_available = self.get_available_disk_space()?;

        // Get counts
        if let Some(storage) = self.blockchain_storage.read().await.as_ref() {
            let chain_stats = storage.get_stats().await;
            stats.block_count = chain_stats.total_blocks;
        }

        stats.snapshot_count = self.snapshot_manager.list_snapshots().await.len() as u32;
        stats.backup_count = self.topology_backup.list_backups()?.len() as u32;

        *self.stats.write().await = stats;

        // Check disk space
        self.check_disk_space().await?;

        Ok(())
    }

    /// Get storage statistics
    pub async fn get_stats(&self) -> StorageStats {
        self.stats.read().await.clone()
    }

    /// Get storage directory
    pub(super) fn get_storage_dir(&self) -> PathBuf {
        if self.config.storage_dir.starts_with("~") {
            let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/tmp"));
            // Safe: we already checked it starts with "~" above
            let relative = self
                .config
                .storage_dir
                .strip_prefix("~")
                .unwrap_or_else(|_| &self.config.storage_dir);
            home.join(relative)
        } else {
            self.config.storage_dir.clone()
        }
    }

    /// Calculate directory size
    pub(super) fn calculate_dir_size(&self, dir: &Path) -> PersistenceResult<u64> {
        let mut size = 0u64;

        for entry in walkdir::WalkDir::new(dir) {
            let entry = entry.map_err(|e| PersistenceError::Io(e.into()))?;
            if entry.file_type().is_file() {
                if let Ok(metadata) = entry.metadata() {
                    size += metadata.len();
                }
            }
        }

        Ok(size)
    }

    /// Get available disk space
    pub(super) fn get_available_disk_space(&self) -> PersistenceResult<u64> {
        // Platform-specific implementation would go here
        // For now, return a placeholder
        Ok(1024 * 1024 * 1024) // 1GB
    }

    /// Check disk space and warn/error if low
    pub(super) async fn check_disk_space(&self) -> PersistenceResult<()> {
        let stats = self.stats.read().await;

        if stats.disk_available < self.config.disk_error_threshold {
            error!(
                "Critical: Disk space below error threshold ({} bytes available)",
                stats.disk_available
            );
            return Err(PersistenceError::InsufficientDiskSpace {
                needed: self.config.disk_error_threshold,
                available: stats.disk_available,
            });
        }

        if stats.disk_available < self.config.disk_warning_threshold {
            warn!(
                "Disk space below warning threshold ({} bytes available)",
                stats.disk_available
            );
        }

        Ok(())
    }
}
