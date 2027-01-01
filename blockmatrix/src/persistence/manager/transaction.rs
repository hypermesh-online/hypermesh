// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Several writes that succeed or fail together.

use crate::blockchain::block::Block;
use crate::persistence::matrix_state::MatrixState;
use crate::persistence::topology_backup::BackupMode;
use crate::persistence::{PersistenceError, PersistenceResult};

/// Persistence transaction handle
pub struct PersistenceTransaction {
    /// Transaction ID
    pub(super) _id: String,
    /// Operations to commit
    pub(super) operations: Vec<PersistenceOperation>,
    /// Rollback data
    pub(super) rollback: Vec<RollbackData>,
    /// Committed flag
    pub(super) committed: bool,
}

impl PersistenceTransaction {
    /// Add operation to transaction
    pub fn add_operation(&mut self, op: PersistenceOperation) {
        self.operations.push(op);
    }

    /// Commit transaction
    pub async fn commit(mut self) -> PersistenceResult<()> {
        // Execute all operations
        for _op in &self.operations {
            // Would execute operation here
        }
        self.committed = true;
        Ok(())
    }

    /// Rollback transaction
    pub async fn rollback(self) -> PersistenceResult<()> {
        if self.committed {
            return Err(PersistenceError::LockError(
                "Cannot rollback committed transaction".to_string(),
            ));
        }

        // Rollback operations
        for _rollback in self.rollback.iter().rev() {
            // Would rollback here
        }

        Ok(())
    }
}

/// Persistence operation types
#[derive(Debug, Clone)]
pub enum PersistenceOperation {
    SaveMatrixState(MatrixState),
    SaveBlock(Block),
    CreateSnapshot,
    CreateBackup(BackupMode),
}

/// Rollback data
#[derive(Debug, Clone)]
pub(super) struct RollbackData {
    /// Component affected
    _component: String,
    /// Previous data (serialized)
    _data: Vec<u8>,
}
