// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The write-ahead log: what was begun is finished after a crash.

use std::fs::OpenOptions;
use tracing::{error, info};

use super::{blocking_io, BlockchainStorage};
use crate::persistence::blockchain_storage::wal::{WalEntry, WalOperation, WalReader, WalWriter};
use crate::persistence::{PersistenceError, PersistenceResult};

impl BlockchainStorage {
    /// Append one entry to the write-ahead log, off the async worker.
    ///
    /// FIX 1: takes the `WalWriter` out of its slot, does the blocking
    /// serialize+write+flush on the blocking pool, then puts it back. The
    /// `wal` write lock is held for the whole round-trip, so no other caller
    /// can observe (or race on) the empty slot.
    ///
    /// An empty slot on entry means a previous blocking task was cancelled or
    /// panicked and the writer was lost. That is reported as an error rather
    /// than skipped: silently dropping WAL entries would degrade crash
    /// recovery invisibly, which is the opposite of the fail-closed contract.
    pub(super) async fn append_to_wal(&self, entry: WalEntry) -> PersistenceResult<()> {
        let mut slot = self.wal.write().await;
        let Some(writer) = slot.take() else {
            return Err(PersistenceError::RecoveryFailed(
                "WAL writer unavailable — refusing to write a block without a \
                 write-ahead log entry"
                    .to_string(),
            ));
        };

        let (writer, result) = tokio::task::spawn_blocking(move || {
            let mut writer = writer;
            let result = writer.write_entry(entry);
            (writer, result)
        })
        .await
        .map_err(|e| {
            PersistenceError::Io(std::io::Error::other(format!(
                "WAL append task failed to complete: {e}"
            )))
        })?;

        *slot = Some(writer);
        result
    }

    /// Truncate the WAL after blocks have been committed to storage.
    ///
    /// Drops the current WAL writer, truncates the file to zero bytes,
    /// then re-opens a fresh WAL writer.
    ///
    /// FIX 1: dropping the old writer flushes it, and the truncate + re-open
    /// are blocking file operations, so the whole swap runs on the blocking
    /// pool. The `wal` write lock is held across it, so the transiently empty
    /// slot is never observable.
    pub(super) async fn truncate_wal(&self) -> PersistenceResult<()> {
        let wal_path = self.storage_dir.join("wal.log");
        let mut wal = self.wal.write().await;
        // Move the existing writer into the blocking task so its flush-on-drop
        // does not run on an async worker either.
        let previous = wal.take();

        let writer = blocking_io(move || {
            drop(previous); // releases the file handle (flushing BufWriter)
            OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(&wal_path)?;
            WalWriter::new(wal_path)
        })
        .await?;

        *wal = Some(writer);
        Ok(())
    }

    /// Replay WAL entries for crash recovery.
    ///
    /// Skips blocks already present in the index (committed before crash)
    /// and only writes blocks that are genuinely missing from storage.
    /// Truncates the WAL after successful replay.
    ///
    /// SECURITY REVIEW REQUIRED: WAL replay integrity check.
    /// Each deserialized block's canonical hash is verified against block.hash.
    /// If they do not match, the entry is logged and skipped -- corrupted or
    /// tampered WAL entries must never propagate into storage.
    /// See papers/HYPERMESH.md Section 7.2.
    pub async fn replay_wal(&self) -> PersistenceResult<u32> {
        let wal_path = self.storage_dir.join("wal.log");
        if !wal_path.exists() {
            return Ok(0);
        }

        info!("Replaying WAL from {:?}", wal_path);
        let entries = WalReader::read_all(&wal_path)?;

        if entries.is_empty() {
            return Ok(0);
        }

        let total = entries.len() as u32;
        let mut replayed = 0u32;

        for entry in &entries {
            if entry.op_type == WalOperation::AddBlock {
                // SECURITY REVIEW REQUIRED: WAL replay integrity check.
                // Verify the block's canonical hash matches its stored hash
                // before committing to storage. A tampered WAL entry will
                // have a mismatched hash and must be rejected.
                let computed = entry.block.calculate_hash();
                if computed != entry.block.hash {
                    error!(
                        "WAL replay: block {} integrity violation \
                         (stored={}, computed={}) -- skipping corrupted entry, \
                         SECURITY REVIEW REQUIRED",
                        entry.block.index, entry.block.hash, computed
                    );
                    continue;
                }

                // Skip blocks already committed to storage
                let already_exists = self
                    .block_index
                    .read()
                    .await
                    .contains_key(&entry.block.hash);
                if already_exists {
                    info!(
                        "WAL replay: block {} already in storage, skipping",
                        entry.block.index
                    );
                    continue;
                }

                self.write_block_to_storage(&entry.block).await?;
                replayed += 1;
            }
        }

        // Truncate WAL -- all entries are now committed
        self.truncate_wal().await?;

        info!(
            "Replayed {} WAL entries ({} skipped, already in storage)",
            replayed,
            total - replayed
        );
        Ok(replayed)
    }

    /// Flush WAL to storage
    ///
    /// FIX 1: the flush is a blocking write; same take/restore round-trip as
    /// [`append_to_wal`](Self::append_to_wal). An absent writer here is not an
    /// error (nothing buffered to flush).
    pub async fn flush_wal(&self) -> PersistenceResult<()> {
        let mut slot = self.wal.write().await;
        let Some(writer) = slot.take() else {
            return Ok(());
        };

        let (writer, result) = tokio::task::spawn_blocking(move || {
            let mut writer = writer;
            let result = writer.flush();
            (writer, result)
        })
        .await
        .map_err(|e| {
            PersistenceError::Io(std::io::Error::other(format!(
                "WAL flush task failed to complete: {e}"
            )))
        })?;

        *slot = Some(writer);
        result
    }
}
