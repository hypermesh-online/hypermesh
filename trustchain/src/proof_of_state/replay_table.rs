// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Single-lock bounded atomic replay and monotonic session-epoch protection.
use anyhow::{anyhow, ensure, Result};
use hypermesh_lib::NetworkId;
use parking_lot::Mutex;
use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, SystemTime};

const RECLAIM_BUDGET: usize = 8;

#[derive(Debug, Clone, Copy)]
struct Row<V> {
    principal: [u8; 32],
    exp: SystemTime,
    val: V,
}

#[derive(Debug, Default)]
struct BoundedMap<V> {
    rows: HashMap<[u8; 32], Row<V>>,
    by_exp: BTreeSet<(SystemTime, [u8; 32])>,
    by_principal: HashMap<[u8; 32], BTreeSet<(SystemTime, [u8; 32])>>,
    #[cfg(test)]
    inspections: usize,
}

impl<V: Copy> BoundedMap<V> {
    fn note_peek(&mut self) {
        #[cfg(test)]
        {
            self.inspections += 1;
        }
    }

    fn remove(&mut self, key: &[u8; 32]) {
        let Some(row) = self.rows.remove(key) else {
            return;
        };
        let ek = (row.exp, *key);
        self.by_exp.remove(&ek);
        if let Some(set) = self.by_principal.get_mut(&row.principal) {
            set.remove(&ek);
            if set.is_empty() {
                self.by_principal.remove(&row.principal);
            }
        }
    }

    fn evict_if_expired(&mut self, key: &[u8; 32], now: SystemTime) {
        if self.rows.get(key).is_some_and(|r| r.exp <= now) {
            self.remove(key);
        }
    }

    fn reclaim_some(&mut self, pk: &[u8; 32], now: SystemTime) {
        for _ in 0..RECLAIM_BUDGET {
            self.note_peek();
            match self.by_exp.first().copied() {
                Some((exp, key)) if exp <= now => self.remove(&key),
                _ => break,
            }
        }
        for _ in 0..RECLAIM_BUDGET {
            self.note_peek();
            let head = self.by_principal.get(pk).and_then(|s| s.first().copied());
            match head {
                Some((exp, key)) if exp <= now => self.remove(&key),
                _ => break,
            }
        }
    }

    fn upsert(&mut self, key: [u8; 32], principal: [u8; 32], exp: SystemTime, val: V) {
        self.remove(&key);
        let ek = (exp, key);
        let row = Row {
            principal,
            exp,
            val,
        };
        self.rows.insert(key, row);
        self.by_exp.insert(ek);
        self.by_principal.entry(principal).or_default().insert(ek);
    }
}

#[derive(Debug, Default)]
struct ReplayState {
    entries: BoundedMap<()>,
    session_epochs: BoundedMap<u64>,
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
        let pk = principal_hash(net, peer_id);
        let sk = scoped_hash(b"hm:epoch:v1", net, peer_id, sid, None);
        let rk = scoped_hash(b"hm:replay:v1", net, peer_id, sid, Some((epoch, nonce)));
        let mut st = self.state.lock();
        st.entries.reclaim_some(&pk, now);
        st.session_epochs.reclaim_some(&pk, now);
        st.entries.evict_if_expired(&rk, now);
        st.session_epochs.evict_if_expired(&sk, now);
        let sess = st.session_epochs.rows.get(&sk).copied();
        if let Some(row) = sess {
            ensure!(epoch >= row.val, "stale session epoch");
        }
        ensure!(!st.entries.rows.contains_key(&rk), "replay detected");
        let new_sess = sess.is_none();
        let full = st.entries.rows.len() >= self.max_entries
            || (new_sess && st.session_epochs.rows.len() >= self.max_entries);
        ensure!(!full, "replay table at capacity");
        st.entries.upsert(rk, pk, exp, ());
        let next = sess.map_or((epoch, exp), |r| (r.val.max(epoch), r.exp.max(exp)));
        st.session_epochs.upsert(sk, pk, next.1, next.0);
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

fn principal_hash(net: NetworkId, peer: &str) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    let len = (peer.len() as u64).to_le_bytes();
    h.update(b"hm:principal:v1").update(&net.0).update(&len);
    *h.update(peer.as_bytes()).finalize().as_bytes()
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

    fn take_inspections(rt: &ReplayTable) -> usize {
        let mut st = rt.state.lock();
        let n = st.entries.inspections + st.session_epochs.inspections;
        st.entries.inspections = 0;
        st.session_epochs.inspections = 0;
        n
    }

    fn assert_indexes_1to1<V>(m: &BoundedMap<V>) {
        assert_eq!(m.by_exp.len(), m.rows.len());
        let by_p: usize = m.by_principal.values().map(BTreeSet::len).sum();
        assert_eq!(by_p, m.rows.len());
        assert!(m.by_principal.values().all(|s| !s.is_empty()));
    }

    fn seed_32() -> ReplayTable {
        let rt = ReplayTable::new(32, Duration::from_secs(60));
        for peer in ["p0", "p1", "p2", "p3"] {
            for n in 0..8u8 {
                assert!(rt.claim(N1, peer, &[1; 32], 1, &[n; 32], t(100)).is_ok());
            }
        }
        rt
    }

    #[test]
    fn zero_full_scans_under_repeated_rejected_claims() {
        let rt = seed_32();
        let _ = take_inspections(&rt);
        for peer in ["p0", "p4"] {
            for i in 0..20u8 {
                let res = rt.claim(N1, peer, &[1; 32], 1, &[100 + i; 32], t(110));
                assert!(err_has(res, "capacity"));
                assert!(take_inspections(&rt) <= 4);
            }
        }
        let dup = rt.claim(N1, "p0", &[1; 32], 1, &[0; 32], t(110));
        assert!(err_has(dup, "replay"));
        let st = rt.state.lock();
        assert_indexes_1to1(&st.entries);
        assert_indexes_1to1(&st.session_epochs);
    }

    #[test]
    fn other_peer_backlog_pops_reclaim_budget() {
        let rt = seed_32();
        assert!(rt.claim(N1, "p4", &[1; 32], 1, &[0; 32], t(160)).is_ok());
        let st = rt.state.lock();
        assert_eq!(st.entries.rows.len(), 32 - RECLAIM_BUDGET + 1);
        assert_indexes_1to1(&st.entries);
        assert_indexes_1to1(&st.session_epochs);
    }

    #[test]
    fn same_peer_backlog_and_session_upsert_consistency() {
        let rt = ReplayTable::new(32, Duration::from_secs(60));
        for n in 0..16u8 {
            assert!(rt.claim(N1, "early", &[1; 32], 1, &[n; 32], t(100)).is_ok());
        }
        for n in 0..12u8 {
            assert!(rt.claim(N1, "late", &[1; 32], 1, &[n; 32], t(105)).is_ok());
        }
        assert!(rt.claim(N1, "late", &[1; 32], 1, &[99; 32], t(165)).is_ok());
        let pk_late = principal_hash(N1, "late");
        {
            let st = rt.state.lock();
            assert_eq!(st.entries.rows.len(), 28 - 2 * RECLAIM_BUDGET + 1);
            let late_len = st
                .entries
                .by_principal
                .get(&pk_late)
                .map_or(0, BTreeSet::len);
            assert_eq!(late_len, 12 - RECLAIM_BUDGET + 1);
            assert_indexes_1to1(&st.entries);
            assert_indexes_1to1(&st.session_epochs);
        }
        assert!(rt
            .claim(N1, "late", &[1; 32], 2, &[100; 32], t(175))
            .is_ok());
        let st = rt.state.lock();
        assert_eq!(st.session_epochs.rows.len(), 1);
        assert_eq!(
            st.session_epochs.by_exp.first().map(|&(e, _)| e),
            Some(t(235))
        );
        assert_eq!(st.entries.by_principal.len(), 1);
        assert_indexes_1to1(&st.entries);
        assert_indexes_1to1(&st.session_epochs);
    }
}
