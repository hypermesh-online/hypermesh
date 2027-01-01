// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Things that are kept one to a file, so that one more costs the same however many there are.

use std::path::PathBuf;

use anyhow::Result;
use serde::de::DeserializeOwned;
use serde::Serialize;
use tracing::warn;

use super::replace_file;

/// A folder of records, or none: then nothing outlives the process.
pub struct RecordFiles(Option<PathBuf>);

impl RecordFiles {
    pub fn new(folder: Option<PathBuf>) -> Self {
        Self(folder)
    }

    /// An id may be anything a peer made up, so the file is named by its hash.
    fn path(&self, id: &str) -> Option<PathBuf> {
        let name = blake3::hash(id.as_bytes()).to_hex();
        Some(self.0.as_ref()?.join(format!("{name}.json")))
    }

    pub fn write(&self, id: &str, record: &impl Serialize) -> Result<()> {
        match self.path(id) {
            Some(path) => replace_file(&path, &serde_json::to_vec(record)?),
            None => Ok(()),
        }
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        match self.path(id) {
            Some(path) => Ok(std::fs::remove_file(path)?),
            None => Ok(()),
        }
    }

    /// Every record that can be read.
    pub fn read<T: DeserializeOwned>(&self) -> Vec<T> {
        let folder = self.0.as_ref().and_then(|dir| std::fs::read_dir(dir).ok());
        let files = folder.into_iter().flatten().flatten();
        let paths = files
            .map(|file| file.path())
            .filter(|path| path.extension().is_some_and(|kind| kind == "json"));
        paths
            .filter_map(|path| {
                let read = std::fs::read(&path).map_err(anyhow::Error::from);
                read.and_then(|bytes| Ok(serde_json::from_slice(&bytes)?))
                    .inspect_err(|e| warn!("Skipped {}: {e:#}", path.display()))
                    .ok()
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "tests/record_files.rs"]
mod tests;
