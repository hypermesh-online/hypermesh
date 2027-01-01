// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! How many of the callers here are from the same home, so that one home cannot
//! take every place.

use dashmap::mapref::entry::Entry;
use dashmap::DashMap;
use std::net::SocketAddr;
use std::sync::Arc;

/// Connections by home. A home has a whole /64 of addresses to itself, so the
/// first half of an address says which it is.
type Held = Arc<DashMap<u64, usize>>;

#[derive(Clone, Default)]
pub(crate) struct Homes(Held);

/// Room for one connection, given back when dropped.
pub(crate) struct Place {
    held: Held,
    home: u64,
}

impl Homes {
    /// Room for one more connection of `caller`, unless its home has `most`.
    pub(super) fn enter(&self, caller: SocketAddr, most: usize) -> Option<Place> {
        let SocketAddr::V6(caller) = caller else {
            return None;
        };
        let home = (u128::from(*caller.ip()) >> 64) as u64;
        let mut held = self.0.entry(home).or_insert(0);
        if *held >= most {
            return None;
        }
        *held += 1;
        Some(Place {
            held: self.0.clone(),
            home,
        })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let Entry::Occupied(mut held) = self.held.entry(self.home) else {
            return;
        };
        *held.get_mut() -= 1;
        if *held.get() == 0 {
            held.remove();
        }
    }
}
