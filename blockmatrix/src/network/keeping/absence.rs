// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! For how long peers have not answered.
//!
//! Only time in which this node ran and other peers did answer is counted: a computer that was
//! switched off for a week, or cut off from the network, has no reason to think that everybody
//! else is gone.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use tracing::warn;

use crate::persistence::replace_file;

/// Seconds without an answer, by node id. Kept in a file, because it takes long to add up.
pub(super) struct Absences {
    seconds: BTreeMap<String, u64>,
    file: PathBuf,
}

impl Absences {
    pub(super) fn in_data_dir(data_dir: &Path) -> Self {
        let file = data_dir.join("absent_peers.json");
        let read = std::fs::read(&file).ok();
        let seconds = read.and_then(|json| serde_json::from_slice(&json).ok());
        Self {
            seconds: seconds.unwrap_or_default(),
            file,
        }
    }

    pub(super) fn reached(&self, peer: &str, limit: Duration) -> bool {
        let absent = self.seconds.get(peer);
        absent.is_some_and(|seconds| *seconds >= limit.as_secs())
    }

    /// `passed` went by. Of the peers in `counted_on`, those not in `present` were absent.
    pub(super) fn note<'a>(
        &mut self,
        passed: Duration,
        counted_on: impl Iterator<Item = &'a String>,
        present: impl Fn(&str) -> bool,
    ) {
        let mut seconds = BTreeMap::new();
        for peer in counted_on.filter(|peer| !present(peer)) {
            let so_far = self.seconds.get(peer).copied().unwrap_or(0);
            // Rounded up, so that short rounds add up too.
            let more = passed.as_millis().div_ceil(1000) as u64;
            seconds.insert(peer.clone(), so_far.saturating_add(more));
        }
        if seconds == self.seconds {
            return;
        }
        self.seconds = seconds;
        if let Err(e) = self.save() {
            warn!("How long peers have been absent is not saved: {e:#}");
        }
    }

    fn save(&self) -> Result<()> {
        replace_file(&self.file, &serde_json::to_vec(&self.seconds)?)
    }
}

#[cfg(test)]
#[path = "tests/absence.rs"]
mod tests;
