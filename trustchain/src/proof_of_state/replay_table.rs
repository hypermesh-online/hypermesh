// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Single-lock bounded atomic replay and monotonic session-epoch protection.
use hypermesh_lib::NetworkId;
use parking_lot::Mutex;
use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, SystemTime};

const RECLAIM_BUDGET: usize = 8;

/// Failure reason returned by [`ReplayTable::claim`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ReplayError {
    /// Table disabled by invalid limits, zero window, or window overflow.
    #[error("replay table disabled")]
    Disabled,
    /// Adding replay TTL to `now` overflowed `SystemTime`.
    #[error("replay expiry overflow")]
    ExpiryOverflow,
    /// Session epoch regressed below the live session high-water mark.
    #[error("stale session epoch")]
    StaleEpoch,
    /// Nonce was already claimed within the active replay window.
    #[error("duplicate replay detected")]
    DuplicateReplay,
    /// Per-principal live entry or session-epoch quota reached.
    #[error("principal replay capacity reached")]
    PrincipalCapacity,
    /// Global live entry or session-epoch quota reached.
    #[error("global replay capacity reached")]
    GlobalCapacity,
}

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
        if self.rows.get(key).is_some_and(|r| r.exp < now) {
            self.remove(key);
        }
    }

    fn reclaim_some(&mut self, pk: &[u8; 32], now: SystemTime) {
        for _ in 0..RECLAIM_BUDGET {
            self.note_peek();
            match self.by_exp.first().copied() {
                Some((exp, key)) if exp < now => self.remove(&key),
                _ => break,
            }
        }
        for _ in 0..RECLAIM_BUDGET {
            self.note_peek();
            let head = self.by_principal.get(pk).and_then(|s| s.first().copied());
            match head {
                Some((exp, key)) if exp < now => self.remove(&key),
                _ => break,
            }
        }
    }

    fn check_capacity(&self, pk: &[u8; 32], max_per: usize, max: usize) -> Result<(), ReplayError> {
        let p_len = self.by_principal.get(pk).map_or(0, BTreeSet::len);
        if p_len >= max_per {
            return Err(ReplayError::PrincipalCapacity);
        }
        if self.rows.len() >= max {
            return Err(ReplayError::GlobalCapacity);
        }
        Ok(())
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
///
/// Callers must call [`Self::claim`] strictly *after* verifying signature, context,
/// and [`Self::is_fresh`].
#[derive(Debug)]
pub struct ReplayTable {
    max_entries: usize,
    max_per_principal: usize,
    max_proof_age: Duration,
    max_clock_skew: Duration,
    ttl: Option<Duration>,
    state: Mutex<ReplayState>,
}

impl ReplayTable {
    /// Construct a replay table with derived retention TTL `max_proof_age + max_clock_skew`.
    ///
    /// Fails closed (disabled) if either cap is zero, `max_per_principal > max_entries`,
    /// or the combined window is zero or overflows `Duration`.
    pub fn from_proof_window(
        max_entries: usize,
        max_per_principal: usize,
        max_proof_age: Duration,
        max_clock_skew: Duration,
    ) -> Self {
        let caps_ok = max_entries > 0 && max_per_principal > 0 && max_per_principal <= max_entries;
        let ttl = max_proof_age
            .checked_add(max_clock_skew)
            .filter(|d| caps_ok && !d.is_zero());
        Self {
            max_entries,
            max_per_principal,
            max_proof_age,
            max_clock_skew,
            ttl,
            state: Mutex::new(ReplayState::default()),
        }
    }

    /// Derived replay retention TTL (`max_proof_age + max_clock_skew`), or `None` if disabled.
    pub fn ttl(&self) -> Option<Duration> {
        self.ttl
    }

    /// Return `true` iff enabled and `now - max_proof_age <= proof_time <= now + max_clock_skew`.
    ///
    /// Both endpoints are inclusive; there is no extra old-side skew beyond `max_proof_age`.
    pub fn is_fresh(&self, proof_time: SystemTime, now: SystemTime) -> bool {
        if self.ttl.is_none() {
            return false;
        }
        match proof_time.duration_since(now) {
            Ok(ahead) => ahead <= self.max_clock_skew,
            Err(behind) => behind.duration() <= self.max_proof_age,
        }
    }

    /// Atomically reclaim bounded expired rows, check epoch and quotas, and claim a nonce.
    ///
    /// Entries stay live while `now <= exp` (expired strictly when `exp < now`).
    /// Callers must call this strictly *after* signature, context, and [`Self::is_fresh`].
    pub fn claim(
        &self,
        net: NetworkId,
        peer_id: &str,
        sid: &[u8; 32],
        epoch: u64,
        nonce: &[u8; 32],
        now: SystemTime,
    ) -> Result<(), ReplayError> {
        let ttl = self.ttl.ok_or(ReplayError::Disabled)?;
        let exp = now.checked_add(ttl).ok_or(ReplayError::ExpiryOverflow)?;
        let pk = principal_hash(net, peer_id);
        let sk = scoped_hash(b"hm:epoch:v1", net, peer_id, sid, None);
        let rk = scoped_hash(b"hm:replay:v1", net, peer_id, sid, Some((epoch, nonce)));
        let mut st = self.state.lock();
        st.entries.reclaim_some(&pk, now);
        st.session_epochs.reclaim_some(&pk, now);
        st.entries.evict_if_expired(&rk, now);
        st.session_epochs.evict_if_expired(&sk, now);
        let sess = st.session_epochs.rows.get(&sk).copied();
        if sess.is_some_and(|r| epoch < r.val) {
            return Err(ReplayError::StaleEpoch);
        }
        if st.entries.rows.contains_key(&rk) {
            return Err(ReplayError::DuplicateReplay);
        }
        st.entries
            .check_capacity(&pk, self.max_per_principal, self.max_entries)?;
        if sess.is_none() {
            st.session_epochs
                .check_capacity(&pk, self.max_per_principal, self.max_entries)?;
        }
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
    use ReplayError::*;

    const N1: NetworkId = NetworkId([1; 16]);
    const N2: NetworkId = NetworkId([2; 16]);
    const NS: Duration = Duration::from_nanos(1);

    fn t(s: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(s)
    }

    fn table(max: usize, per: usize) -> ReplayTable {
        ReplayTable::from_proof_window(max, per, Duration::from_secs(60), Duration::from_secs(5))
    }

    fn c(
        rt: &ReplayTable,
        net: NetworkId,
        peer: &str,
        sid: u8,
        epoch: u64,
        nonce: u8,
        now: SystemTime,
    ) -> Result<(), ReplayError> {
        rt.claim(net, peer, &[sid; 32], epoch, &[nonce; 32], now)
    }

    #[test]
    fn disabled_overflow_and_inclusive_window_boundary() {
        let (zero, age, skew) = (
            Duration::ZERO,
            Duration::from_secs(60),
            Duration::from_secs(5),
        );
        let disabled = [
            ReplayTable::from_proof_window(0, 1, age, skew),
            ReplayTable::from_proof_window(4, 0, age, skew),
            ReplayTable::from_proof_window(4, 5, age, skew),
            ReplayTable::from_proof_window(4, 2, zero, zero),
            ReplayTable::from_proof_window(4, 2, Duration::MAX, NS),
        ];
        for rt in &disabled {
            assert_eq!(rt.ttl(), None);
            assert!(!rt.is_fresh(t(100), t(100)));
            assert_eq!(c(rt, N1, "a", 1, 1, 1, t(100)), Err(Disabled));
        }
        let ov = ReplayTable::from_proof_window(4, 2, Duration::MAX, zero);
        assert_eq!(c(&ov, N1, "a", 1, 1, 1, t(100)), Err(ExpiryOverflow));
        let rt = table(8, 4);
        assert_eq!(rt.ttl(), Some(age + skew));
        let (p, t_min, t_max) = (t(200), t(200) - skew, t(200) + age);
        assert!(!rt.is_fresh(p, t_min - NS) && rt.is_fresh(p, t_min));
        assert!(rt.is_fresh(p, t_max) && !rt.is_fresh(p, t_max + NS));
        assert_eq!(c(&rt, N1, "a", 1, 1, 1, t_min), Ok(()));
        assert_eq!(c(&rt, N1, "a", 1, 1, 1, t_max), Err(DuplicateReplay));
        assert_eq!(c(&rt, N1, "a", 1, 1, 1, t_max + NS), Ok(()));
    }

    #[test]
    fn per_principal_global_and_session_atomicity() {
        let rt = table(4, 2);
        assert_eq!(c(&rt, N1, "a", 1, 2, 1, t(100)), Ok(()));
        assert_eq!(c(&rt, N1, "a", 1, 5, 2, t(100)), Ok(()));
        assert_eq!(c(&rt, N1, "a", 1, 5, 3, t(101)), Err(PrincipalCapacity));
        assert_eq!(c(&rt, N1, "b", 1, 2, 1, t(101)), Ok(()));
        assert_eq!(c(&rt, N2, "a", 1, 2, 1, t(101)), Ok(()));
        assert_eq!(c(&rt, N1, "c", 1, 1, 1, t(102)), Err(GlobalCapacity));
        assert_eq!(c(&rt, N1, "a", 1, 5, 2, t(102)), Err(DuplicateReplay));
        assert_eq!(c(&rt, N1, "a", 1, 4, 9, t(102)), Err(StaleEpoch));
        assert_eq!(c(&rt, N1, "a", 1, 5, 3, t(165) + NS), Ok(()));

        let sess = table(4, 2);
        assert_eq!(c(&sess, N1, "a", 1, 5, 1, t(100)), Ok(()));
        assert_eq!(c(&sess, N1, "a", 2, 5, 1, t(100)), Ok(()));
        assert_eq!(c(&sess, N1, "a", 3, 5, 1, t(101)), Err(PrincipalCapacity));
        assert_eq!(c(&sess, N1, "b", 1, 5, 1, t(101)), Ok(()));

        let wb = table(3, 2);
        let (pka, pkb) = (principal_hash(N1, "a"), principal_hash(N1, "b"));
        {
            let mut st = wb.state.lock();
            st.session_epochs.upsert([1; 32], pka, t(200), 1);
            st.session_epochs.upsert([2; 32], pka, t(200), 1);
        }
        assert_eq!(c(&wb, N1, "a", 3, 1, 1, t(100)), Err(PrincipalCapacity));
        wb.state
            .lock()
            .session_epochs
            .upsert([3; 32], pkb, t(200), 1);
        assert_eq!(c(&wb, N1, "c", 1, 1, 1, t(100)), Err(GlobalCapacity));
        let st = wb.state.lock();
        assert_eq!(
            (st.entries.rows.len(), st.session_epochs.rows.len()),
            (0, 3)
        );
        assert_indexes_1to1(&st.entries);
        assert_indexes_1to1(&st.session_epochs);
    }

    #[test]
    fn concurrent_claim_single_winner() {
        let rt = table(8, 8);
        let (ok, err, bar) = (AtomicUsize::new(0), AtomicUsize::new(0), Barrier::new(8));
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    bar.wait();
                    let r = c(&rt, N1, "p", 3, 1, 9, t(100));
                    ok.fetch_add(usize::from(r.is_ok()), Ordering::Relaxed);
                    err.fetch_add(usize::from(r == Err(DuplicateReplay)), Ordering::Relaxed);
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

    fn seed_32(max: usize, per: usize) -> ReplayTable {
        let rt = ReplayTable::from_proof_window(max, per, Duration::from_secs(60), Duration::ZERO);
        for peer in ["p0", "p1", "p2", "p3"] {
            for n in 0..8u8 {
                assert_eq!(c(&rt, N1, peer, 1, 1, n, t(100)), Ok(()));
            }
        }
        rt
    }

    #[test]
    fn zero_full_scans_under_repeated_rejected_claims() {
        let rt = seed_32(40, 8);
        let _ = take_inspections(&rt);
        for i in 0..20u8 {
            assert_eq!(
                c(&rt, N1, "p0", 1, 1, 100 + i, t(110)),
                Err(PrincipalCapacity)
            );
            assert!(take_inspections(&rt) <= 4);
        }
        for n in 0..8u8 {
            assert_eq!(c(&rt, N1, "p4", 1, 1, n, t(100)), Ok(()));
        }
        let _ = take_inspections(&rt);
        for i in 0..20u8 {
            assert_eq!(c(&rt, N1, "p5", 1, 1, i, t(110)), Err(GlobalCapacity));
            assert!(take_inspections(&rt) <= 4);
        }
        assert_eq!(c(&rt, N1, "p0", 1, 1, 0, t(110)), Err(DuplicateReplay));
        let st = rt.state.lock();
        assert_indexes_1to1(&st.entries);
        assert_indexes_1to1(&st.session_epochs);
    }

    #[test]
    fn other_peer_backlog_pops_reclaim_budget() {
        let rt = seed_32(32, 8);
        assert_eq!(c(&rt, N1, "p4", 1, 1, 0, t(160) + NS), Ok(()));
        let st = rt.state.lock();
        assert_eq!(st.entries.rows.len(), 32 - RECLAIM_BUDGET + 1);
        assert_indexes_1to1(&st.entries);
        assert_indexes_1to1(&st.session_epochs);
    }

    #[test]
    fn same_peer_backlog_and_session_upsert_consistency() {
        let rt = ReplayTable::from_proof_window(32, 32, Duration::from_secs(60), Duration::ZERO);
        for n in 0..16u8 {
            assert!(rt.claim(N1, "early", &[1; 32], 1, &[n; 32], t(100)).is_ok());
        }
        for n in 0..12u8 {
            assert!(rt.claim(N1, "late", &[1; 32], 1, &[n; 32], t(105)).is_ok());
        }
        assert!(rt
            .claim(N1, "late", &[1; 32], 1, &[99; 32], t(165) + NS)
            .is_ok());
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
