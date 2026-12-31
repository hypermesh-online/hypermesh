// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! A value that a restart does not lose, in a JSON file of its own.

use anyhow::{Context, Result};
use serde::{de::DeserializeOwned, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};

use super::replace_file;

/// All clones are the same value.
#[derive(Debug, Clone, Default)]
pub struct Kept<T> {
    value: Arc<RwLock<T>>,
    /// Without one the value lasts as long as the program.
    file: Option<PathBuf>,
}

impl<T: Clone + Default + Serialize + DeserializeOwned> Kept<T> {
    /// What the file says, or the default if there is none. An unreadable one is an error.
    pub fn in_file(file: PathBuf) -> Result<Self> {
        let value = match std::fs::read(&file) {
            Ok(json) => serde_json::from_slice(&json)
                .with_context(|| format!("{} is damaged", file.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => T::default(),
            Err(e) => return Err(e).with_context(|| format!("read {}", file.display())),
        };
        Ok(Self {
            value: Arc::new(RwLock::new(value)),
            file: Some(file),
        })
    }

    pub fn read<R>(&self, look: impl FnOnce(&T) -> R) -> R {
        look(&self.value.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// `edit` returns whether it changed anything. The change counts once it is in the file.
    pub fn change(&self, edit: impl FnOnce(&mut T) -> bool) -> Result<()> {
        let mut value = self.value.write().unwrap_or_else(PoisonError::into_inner);
        let mut changed = value.clone();
        if !edit(&mut changed) {
            return Ok(());
        }
        if let Some(file) = &self.file {
            replace_file(file, &serde_json::to_vec(&changed)?)?;
        }
        *value = changed;
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests/kept.rs"]
mod tests;
