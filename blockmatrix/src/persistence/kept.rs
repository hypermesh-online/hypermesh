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
    held: Arc<RwLock<Held<T>>>,
    /// Without one the value lasts as long as the program.
    file: Option<PathBuf>,
}

#[derive(Debug, Default)]
struct Held<T> {
    value: T,
    /// The file does not say so yet.
    unsaved: bool,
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
        let unsaved = false;
        Ok(Self {
            held: Arc::new(RwLock::new(Held { value, unsaved })),
            file: Some(file),
        })
    }

    pub fn read<R>(&self, look: impl FnOnce(&T) -> R) -> R {
        look(
            &self
                .held
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .value,
        )
    }

    /// `edit` returns whether it changed anything. The change counts once it is in the file.
    pub fn change(&self, edit: impl FnOnce(&mut T) -> bool) -> Result<()> {
        let mut held = self.held.write().unwrap_or_else(PoisonError::into_inner);
        let mut value = held.value.clone();
        if !edit(&mut value) {
            return Ok(());
        }
        self.save(&value)?;
        *held = Held {
            value,
            unsaved: false,
        };
        Ok(())
    }

    /// The same, but the change counts until a restart even if it does not get into the file. That
    /// is an error too, and the next call tries again.
    pub fn insist(&self, edit: impl FnOnce(&mut T) -> bool) -> Result<()> {
        let mut held = self.held.write().unwrap_or_else(PoisonError::into_inner);
        held.unsaved |= edit(&mut held.value);
        if held.unsaved {
            self.save(&held.value)?;
            held.unsaved = false;
        }
        Ok(())
    }

    fn save(&self, value: &T) -> Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        replace_file(file, &serde_json::to_vec(value)?)
    }
}

#[cfg(test)]
#[path = "tests/kept.rs"]
mod tests;
