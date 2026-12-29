// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What a node keeps for others is meant for all of them: nobody gets more than an eighth of it.
//!
//! Otherwise the first one who stores a lot uses it up, and there is nothing for those who come
//! later. The file list, the messages and invites go by this rule on every network, the lent disk
//! where anybody may join.

use std::collections::HashMap;

const SHARES: u64 = 8;

/// The most that one may have of `room`.
pub fn share_of(room: u64) -> u64 {
    room / SHARES
}

/// Why something is not kept. It is told to whom it belongs, so it says no figures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NoRoom {
    #[error("this node has no room left for it")]
    ForAnybody,
    #[error("this node keeps no more for you, so that there is room for others")]
    ForYou,
}

/// How many bytes are kept, and for whom.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shares {
    all: u64,
    each: HashMap<String, u64>,
}

impl Shares {
    pub fn all(&self) -> u64 {
        self.all
    }

    pub fn of(&self, whom: &str) -> u64 {
        self.each.get(whom).copied().unwrap_or(0)
    }

    pub fn add(&mut self, whom: &str, bytes: u64) {
        self.all = self.all.saturating_add(bytes);
        match self.each.get_mut(whom) {
            Some(sum) => *sum = sum.saturating_add(bytes),
            None => drop(self.each.insert(whom.to_string(), bytes)),
        }
    }

    pub fn remove(&mut self, whom: &str, bytes: u64) {
        self.all = self.all.saturating_sub(bytes);
        let Some(sum) = self.each.get_mut(whom) else {
            return;
        };
        *sum = sum.saturating_sub(bytes);
        if *sum == 0 {
            self.each.remove(whom);
        }
    }

    /// Whether what is in `more` fits into `room` as well.
    pub fn admit(&self, more: &Self, room: u64) -> Result<(), NoRoom> {
        if self.all.saturating_add(more.all) > room {
            return Err(NoRoom::ForAnybody);
        }
        let too_much =
            |(whom, bytes): (&String, &u64)| self.of(whom).saturating_add(*bytes) > share_of(room);
        if more.each.iter().any(too_much) {
            return Err(NoRoom::ForYou);
        }
        Ok(())
    }
}

impl<'a> FromIterator<(&'a str, u64)> for Shares {
    fn from_iter<I: IntoIterator<Item = (&'a str, u64)>>(kept: I) -> Self {
        let mut shares = Self::default();
        for (whom, bytes) in kept {
            shares.add(whom, bytes);
        }
        shares
    }
}

#[cfg(test)]
#[path = "tests/fair_share.rs"]
mod tests;
