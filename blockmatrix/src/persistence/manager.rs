// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Persistence manager
//!
//! Unified interface for all persistence operations with background
//! processing, transaction support, and disk monitoring.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

use super::{
    blockchain_storage::{BlockQuery, BlockchainStorage},
    matrix_state::{MatrixState, MatrixStateSerializer, SerializationFormat},
    recovery::{RecoveryManager, RecoveryReport},
    snapshots::{SnapshotManager, SnapshotSchedule},
    topology_backup::{BackupMode, TopologyBackup},
    PersistenceError, PersistenceResult,
};

use super::topology_backup::NetworkTopology;
use crate::blockchain::block::Block;

mod disk_space;
mod transaction;
pub use disk_space::StorageStats;
pub use transaction::{PersistenceOperation, PersistenceTransaction};

/// Serde helper for SerializationFormat
mod serialization_format_serde {
    use super::SerializationFormat;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(format: &SerializationFormat, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let s = match format {
            SerializationFormat::Bincode => "bincode",
            SerializationFormat::Json => "json",
            SerializationFormat::MessagePack => "messagepack",
        };
        serializer.serialize_str(s)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<SerializationFormat, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        match s.as_str() {
            "bincode" => Ok(SerializationFormat::Bincode),
            "json" => Ok(SerializationFormat::Json),
            "messagepack" => Ok(SerializationFormat::MessagePack),
            _ => Err(serde::de::Error::custom(format!("Unknown format: {s}"))),
        }
    }
}

/// Persistence configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistenceConfig {
    /// Base storage directory
    pub storage_dir: PathBuf,
    /// Enable compression
    pub enable_compression: bool,
    /// Compression level (1-22)
    pub compression_level: i32,
    /// Matrix state format (stored as string for serialization)
    #[serde(with = "serialization_format_serde")]
    pub matrix_format: SerializationFormat,
    /// Snapshot schedule
    pub snapshot_schedule: SnapshotSchedule,
    /// Maximum snapshots to keep
    pub max_snapshots: usize,
    /// Maximum topology backups to keep
    pub max_backups: usize,
    /// Enable background persistence
    pub enable_background: bool,
    /// Background save interval (seconds)
    pub background_interval_secs: u64,
    /// Disk space warning threshold (bytes)
    pub disk_warning_threshold: u64,
    /// Disk space error threshold (bytes)
    pub disk_error_threshold: u64,
}

impl Default for PersistenceConfig {
    fn default() -> Self {
        Self {
            storage_dir: PathBuf::from("~/.blockmatrix"),
            enable_compression: true,
            compression_level: 3,
            matrix_format: SerializationFormat::Bincode,
            snapshot_schedule: SnapshotSchedule::TimeBased {
                interval_secs: 3600,
            },
            max_snapshots: 10,
            max_backups: 5,
            enable_background: true,
            background_interval_secs: 300,             // 5 minutes
            disk_warning_threshold: 100 * 1024 * 1024, // 100MB
            disk_error_threshold: 10 * 1024 * 1024,    // 10MB
        }
    }
}

/// Unified persistence manager
pub struct PersistenceManager {
    /// Configuration
    config: Arc<PersistenceConfig>,
    /// Node ID
    node_id: String,
    /// Matrix state serializer
    matrix_serializer: Arc<MatrixStateSerializer>,
    /// Blockchain storage
    blockchain_storage: Arc<RwLock<Option<BlockchainStorage>>>,
    /// Topology backup handler
    topology_backup: Arc<TopologyBackup>,
    /// Snapshot manager
    snapshot_manager: Arc<SnapshotManager>,
    /// Recovery manager
    recovery_manager: Arc<Mutex<RecoveryManager>>,
    /// Background save handle
    background_handle: Arc<RwLock<Option<JoinHandle<()>>>>,
    /// Storage statistics
    stats: Arc<RwLock<StorageStats>>,
    /// Transaction counter
    transaction_counter: Arc<RwLock<u64>>,
}

impl PersistenceManager {
    /// Create new persistence manager
    pub async fn new(config: PersistenceConfig, node_id: String) -> PersistenceResult<Self> {
        // Expand home directory
        let storage_dir = if config.storage_dir.starts_with("~") {
            let home = dirs::home_dir().ok_or_else(|| {
                PersistenceError::InvalidPath("Cannot determine home directory".to_string())
            })?;
            let relative_path = config.storage_dir.strip_prefix("~").map_err(|_| {
                PersistenceError::InvalidPath("Invalid home directory path".to_string())
            })?;
            home.join(relative_path)
        } else {
            config.storage_dir.clone()
        };

        // Create directory structure
        let node_dir = storage_dir.join(&node_id);
        std::fs::create_dir_all(&node_dir)?;

        // Initialize components
        let matrix_serializer =
            MatrixStateSerializer::new(config.matrix_format, config.enable_compression)
                .with_compression_level(config.compression_level);

        let blockchain_storage =
            BlockchainStorage::new(storage_dir.clone(), node_id.clone()).await?;

        let topology_backup = TopologyBackup::new(storage_dir.clone(), node_id.clone())?;

        let mut snapshot_manager = SnapshotManager::new(
            storage_dir.clone(),
            node_id.clone(),
            config.snapshot_schedule.clone(),
        )
        .await?;
        snapshot_manager.set_max_snapshots(config.max_snapshots);

        let recovery_manager = RecoveryManager::new(storage_dir.clone(), node_id.clone());

        let manager = Self {
            config: Arc::new(config),
            node_id,
            matrix_serializer: Arc::new(matrix_serializer),
            blockchain_storage: Arc::new(RwLock::new(Some(blockchain_storage))),
            topology_backup: Arc::new(topology_backup),
            snapshot_manager: Arc::new(snapshot_manager),
            recovery_manager: Arc::new(Mutex::new(recovery_manager)),
            background_handle: Arc::new(RwLock::new(None)),
            stats: Arc::new(RwLock::new(StorageStats::default())),
            transaction_counter: Arc::new(RwLock::new(0)),
        };

        // Update initial stats
        manager.update_stats().await?;

        // Start background persistence if enabled
        if manager.config.enable_background {
            manager.start_background_persistence().await?;
        }

        Ok(manager)
    }

    /// Save matrix state
    pub async fn save_matrix_state(&self, state: &MatrixState) -> PersistenceResult<()> {
        debug!("Saving matrix state");

        let serialized = self.matrix_serializer.serialize(state)?;

        let state_file = self
            .get_storage_dir()
            .join(&self.node_id)
            .join("matrix")
            .join("coordinates.bin");

        let parent_dir = state_file
            .parent()
            .ok_or_else(|| PersistenceError::InvalidPath("Invalid state file path".to_string()))?;
        std::fs::create_dir_all(parent_dir)?;
        std::fs::write(&state_file, serialized)?;

        info!(
            "Saved matrix state ({} neighbors, {} cache entries)",
            state.neighbors.len(),
            state.distance_cache.len()
        );

        Ok(())
    }

    /// Load matrix state
    pub async fn load_matrix_state(&self) -> PersistenceResult<Option<MatrixState>> {
        let state_file = self
            .get_storage_dir()
            .join(&self.node_id)
            .join("matrix")
            .join("coordinates.bin");

        if !state_file.exists() {
            return Ok(None);
        }

        let data = std::fs::read(&state_file)?;
        let state = self.matrix_serializer.deserialize(&data)?;

        Ok(Some(state))
    }

    /// Save block to blockchain storage (WAL first, then block files).
    pub async fn save_block(&self, block: &Block) -> PersistenceResult<()> {
        if let Some(storage) = self.blockchain_storage.read().await.as_ref() {
            storage.write_block(block).await?;
        }
        Ok(())
    }

    /// Load block from blockchain storage
    pub async fn load_block(&self, query: BlockQuery) -> PersistenceResult<Option<Block>> {
        if let Some(storage) = self.blockchain_storage.read().await.as_ref() {
            storage.read_block(query).await
        } else {
            Ok(None)
        }
    }

    /// Create topology backup
    pub async fn create_topology_backup(
        &self,
        topology: &NetworkTopology,
        mode: BackupMode,
    ) -> PersistenceResult<PathBuf> {
        match mode {
            BackupMode::Full => self.topology_backup.create_full_backup(topology).await,
            BackupMode::Essential => self.topology_backup.create_essential_backup(topology).await,
            BackupMode::Incremental => {
                // Need previous backup for incremental
                let backups = self.topology_backup.list_backups()?;
                if let Some(latest) = backups.first() {
                    let previous = self.topology_backup.restore_backup(&latest.path).await?;
                    self.topology_backup
                        .create_incremental_backup(topology, &previous)
                        .await
                } else {
                    // Fall back to full backup if no previous
                    self.topology_backup.create_full_backup(topology).await
                }
            }
        }
    }

    /// Create snapshot
    pub async fn create_snapshot(&self) -> PersistenceResult<String> {
        // Collect all data for snapshot
        let snapshot_data = self.collect_snapshot_data().await?;

        self.snapshot_manager
            .create_snapshot(|| Ok(snapshot_data), super::snapshots::SnapshotType::Full)
            .await
    }

    /// Begin transaction
    pub async fn begin_transaction(&self) -> PersistenceResult<PersistenceTransaction> {
        let mut counter = self.transaction_counter.write().await;
        *counter += 1;

        Ok(PersistenceTransaction {
            _id: format!("txn_{counter}"),
            operations: Vec::new(),
            rollback: Vec::new(),
            committed: false,
        })
    }

    /// Perform recovery
    pub async fn recover(&self) -> PersistenceResult<RecoveryReport> {
        let mut recovery = self.recovery_manager.lock().await;
        recovery.recover_all().await
    }

    /// Verify integrity
    pub async fn verify_integrity(&self) -> PersistenceResult<bool> {
        let mut recovery = self.recovery_manager.lock().await;
        recovery.verify_integrity().await
    }

    /// Start background persistence
    async fn start_background_persistence(&self) -> PersistenceResult<()> {
        // Clone the Arc references we need for the background task
        let snapshot_manager = Arc::clone(&self.snapshot_manager);
        let topology_backup = Arc::clone(&self.topology_backup);
        let _stats_update = Arc::clone(&self.stats);
        let _storage_dir_clone = self.get_storage_dir();
        let _node_id_clone = self.node_id.clone();
        let max_backups = self.config.max_backups;
        let interval_secs = self.config.background_interval_secs;

        let handle = tokio::spawn(async move {
            let mut interval =
                tokio::time::interval(tokio::time::Duration::from_secs(interval_secs));

            loop {
                interval.tick().await;

                // Check if snapshot needed
                if snapshot_manager.should_snapshot().await {
                    // Note: Can't call create_snapshot here as it needs full manager
                    // This is a limitation of the background task - it can only check
                    debug!("Snapshot needed but creation requires full manager context");
                }

                // Cleanup old backups
                if let Err(e) = topology_backup.cleanup_old_backups(max_backups) {
                    warn!("Failed to cleanup backups: {}", e);
                }
            }
        });

        *self.background_handle.write().await = Some(handle);

        info!(
            "Started background persistence (interval: {}s)",
            interval_secs
        );

        Ok(())
    }

    /// Stop background persistence
    pub async fn stop_background_persistence(&self) {
        if let Some(handle) = self.background_handle.write().await.take() {
            handle.abort();
            info!("Stopped background persistence");
        }
    }

    /// Flush all pending writes
    pub async fn flush(&self) -> PersistenceResult<()> {
        if let Some(storage) = self.blockchain_storage.read().await.as_ref() {
            storage.flush_wal().await?;
        }
        Ok(())
    }

    /// Shutdown persistence manager
    pub async fn shutdown(&self) -> PersistenceResult<()> {
        info!("Shutting down persistence manager");

        // Stop background tasks
        self.stop_background_persistence().await;

        // Flush pending writes
        self.flush().await?;

        // Final stats update
        self.update_stats().await?;

        info!("Persistence manager shutdown complete");

        Ok(())
    }

    /// Collect all data for snapshot
    async fn collect_snapshot_data(&self) -> PersistenceResult<SnapshotData> {
        let matrix_state = self.load_matrix_state().await?;

        // Get latest blocks
        let mut recent_blocks = Vec::new();
        if let Some(storage) = self.blockchain_storage.read().await.as_ref() {
            let metadata = storage.get_metadata().await;
            if metadata.total_blocks > 0 {
                let start = metadata.chain_height.saturating_sub(9);
                recent_blocks = storage.read_range(start, metadata.chain_height).await?;
            }
        }

        Ok(SnapshotData {
            matrix_state,
            recent_blocks,
            timestamp: chrono::Utc::now(),
        })
    }
}

/// S3.0/B1: the `PersistenceManager` IS the chain's durable block sink.
///
/// [`save_block`](PersistenceManager::save_block) already writes the WAL entry
/// before the block file and truncates the WAL on commit, so implementing the
/// trait over it gives `NodeBlockchain` crash-safe write-through for free —
/// exactly the guarantee the two hand-written `save_block` call sites in the
/// node binary provided for genesis and the hardware block only.
#[async_trait::async_trait]
impl crate::blockchain::block_sink::BlockSink for PersistenceManager {
    async fn persist_block(&self, block: &Block) -> Result<(), String> {
        self.save_block(block)
            .await
            .map_err(|e| format!("persistence manager: {e}"))
    }
}

/// Data included in snapshots
#[derive(Debug, Serialize, Deserialize)]
struct SnapshotData {
    matrix_state: Option<MatrixState>,
    recent_blocks: Vec<Block>,
    timestamp: chrono::DateTime<chrono::Utc>,
}

#[cfg(test)]
#[path = "tests/manager.rs"]
mod tests;
