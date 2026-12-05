// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Single-lock bounded atomic replay and monotonic session-epoch protection.
use anyhow::{anyhow, ensure, Result};
use hypermesh_lib::NetworkId;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::time::{Duration, SystemTime};

#[derive(Debug, Default)]
struct ReplayState {
    entries: HashMap<[u8; 32], SystemTime>,
    session_epochs: HashMap<[u8; 32], (u64, SystemTime)>,
}

/// Bounded atomic replay and monotonic session-epoch guard (fail-closed, no live eviction).
#[derive(Debug)]
pub struct ReplayTable {
    max_entries: usize,
    ttl: Duration,
    state: Mutex<ReplayState>,
}

impl ReplayTable {
    /// Construct a bounded replay table with fixed capacity and entry TTL.
    pub fn new(max_entries: usize, ttl: Duration) -> Self {
        Self {
            max_entries,
            ttl,
            state: Mutex::new(ReplayState::default()),
        }
    }

    /// Atomically prune expired entries, enforce monotonic epoch floor and capacity, and claim nonce.
    pub fn claim(
        &self,
        net: NetworkId,
        peer_id: &str,
        sid: &[u8; 32],
        epoch: u64,
        nonce: &[u8; 32],
        now: SystemTime,
    ) -> Result<()> {
        let enabled = self.max_entries > 0 && !self.ttl.is_zero();
        ensure!(enabled, "replay table disabled");
        let exp = now
            .checked_add(self.ttl)
            .ok_or_else(|| anyhow!("replay expiry overflow"))?;
        let sk = scoped_hash(b"hm:epoch:v1", net, peer_id, sid, None);
        let rk = scoped_hash(b"hm:replay:v1", net, peer_id, sid, Some((epoch, nonce)));
        let mut st = self.state.lock();
        st.entries.retain(|_, e| *e > now);
        st.session_epochs.retain(|_, (_, e)| *e > now);
        if let Some(&(hi, _)) = st.session_epochs.get(&sk) {
            ensure!(epoch >= hi, "stale session epoch");
        }
        ensure!(!st.entries.contains_key(&rk), "replay detected");
        let new_sess = !st.session_epochs.contains_key(&sk);
        let full = st.entries.len() >= self.max_entries
            || (new_sess && st.session_epochs.len() >= self.max_entries);
        ensure!(!full, "replay table at capacity");
        st.entries.insert(rk, exp);
        let prev = st.session_epochs.get(&sk).copied();
        let next = prev.map_or((epoch, exp), |(h, e)| (h.max(epoch), e.max(exp)));
        st.session_epochs.insert(sk, next);
        Ok(())
    }
}

fn scoped_hash(
    tag: &[u8],
    net: NetworkId,
    peer: &str,
    sid: &[u8; 32],
    tail: Option<(u64, &[u8; 32])>,
) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    let len = (peer.len() as u64).to_le_bytes();
    h.update(tag).update(&net.0).update(&len);
    h.update(peer.as_bytes()).update(sid);
    if let Some((epoch, nonce)) = tail {
        h.update(&epoch.to_le_bytes()).update(nonce);
    }
    *h.finalize().as_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Barrier,
    };

    const N1: NetworkId = NetworkId([1; 16]);
    const N2: NetworkId = NetworkId([2; 16]);

    fn t(s: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(s)
    }
    fn err_has(r: Result<()>, needle: &str) -> bool {
        r.err().is_some_and(|e| e.to_string().contains(needle))
    }

    #[test]
    fn bounds_expiry_epoch_floor_and_no_live_eviction() {
        let d60 = Duration::from_secs(60);
        let c = |r: &ReplayTable, n, s, e, k, tm| r.claim(n, "p", &[s; 32], e, &[k; 32], t(tm));
        assert!(c(&ReplayTable::new(0, d60), N1, 1, 1, 1, 100).is_err());
        assert!(c(&ReplayTable::new(4, Duration::ZERO), N1, 1, 1, 1, 100).is_err());
        assert!(c(&ReplayTable::new(4, Duration::MAX), N1, 1, 1, 1, 100).is_err());
        let rt = ReplayTable::new(8, d60);
        assert!(c(&rt, N1, 1, 2, 1, 100).is_ok() && err_has(c(&rt, N1, 1, 2, 1, 100), "replay"));
        assert!(c(&rt, N1, 1, 2, 2, 100).is_ok() && c(&rt, N1, 1, 5, 3, 100).is_ok());
        assert!(err_has(c(&rt, N1, 1, 4, 4, 100), "stale"));
        assert!(c(&rt, N2, 1, 2, 1, 100).is_ok() && c(&rt, N1, 2, 2, 1, 100).is_ok());
        let cap = ReplayTable::new(2, d60);
        assert!(c(&cap, N1, 1, 1, 1, 100).is_ok() && c(&cap, N1, 1, 1, 2, 100).is_ok());
        assert!(err_has(c(&cap, N1, 1, 1, 3, 101), "capacity"));
        assert!(err_has(c(&cap, N1, 1, 1, 1, 102), "replay") && c(&cap, N1, 1, 1, 3, 160).is_ok());
        let sess = ReplayTable::new(2, d60);
        assert!(c(&sess, N1, 1, 5, 1, 100).is_ok() && c(&sess, N1, 2, 5, 1, 100).is_ok());
        assert!(err_has(c(&sess, N1, 3, 5, 1, 101), "capacity"));
        assert!(err_has(c(&sess, N1, 1, 4, 9, 102), "stale") && c(&sess, N1, 3, 5, 1, 160).is_ok());
    }

    #[test]
    fn concurrent_claim_single_winner() {
        let rt = ReplayTable::new(8, Duration::from_secs(60));
        let (ok, err, bar) = (AtomicUsize::new(0), AtomicUsize::new(0), Barrier::new(8));
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    bar.wait();
                    let hit = rt.claim(N1, "p", &[3; 32], 1, &[9; 32], t(100)).is_ok();
                    (if hit { &ok } else { &err }).fetch_add(1, Ordering::Relaxed);
                });
            }
        });
        assert_eq!(
            (ok.load(Ordering::Relaxed), err.load(Ordering::Relaxed)),
            (1, 7)
        );
    }
}
