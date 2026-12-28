// Copyright (C) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The gate's maps in the kernel: reading them, and writing the bindings it asks for.

use super::super::validation::bootstrap_to_bytes;
use super::*;
use anyhow::{bail, ensure, Context};
use aya::maps::PerCpuArray;
use aya::maps::{Array, HashMap as BpfHashMap, IterableMap, Map, MapData, MapError};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use EnforcementError::{Lost, NotAttached, Rejected};
type Enforced<T> = std::result::Result<T, EnforcementError>;
type Binding = (BindingKey, BindingState, Instant);
type Key = [u8; HM_KEY_LEN];
type Maps<'a> = (
    BpfHashMap<&'a mut MapData, Key, [u8; HM_VALUE_LEN]>,
    Array<&'a mut MapData, [u8; HM_BOOTSTRAP_LEN]>,
    PerCpuArray<&'a mut MapData, u64>,
);
const NOEXIST: u64 = 1; // BPF_NOEXIST
const EXIST: u64 = 2; // BPF_EXIST

impl Bindings {
    /// Verify the kernel, then delete bindings past deadline; any failure is sticky loss.
    fn check<'b>(&mut self, bpf: Option<&'b mut aya::Bpf>) -> Enforced<Maps<'b>> {
        let att = self.att.clone().ok_or(NotAttached)?;
        if let Some(why) = &self.lost {
            return Err(Lost(why.clone()));
        }
        let now = Instant::now();
        let due: Vec<_> = self.deadlines.iter().filter(|e| *e.1 <= now).collect();
        let due: Vec<BindingKey> = due.into_iter().map(|e| *e.0).collect();
        let held = bpf.ok_or_else(|| anyhow!("loaded object released"));
        let checked = held.and_then(|bpf| verify_kernel(&att, bpf));
        let checked = checked.and_then(|mut m| self.delete(&mut m, &due).map(|_| m));
        checked.map_err(|e| Lost(self.lost.insert(format!("{e:#}")).clone()))
    }
    /// `check` through the object this table holds; used by the expiry timer.
    fn sweep(&mut self) -> Enforced<()> {
        let loaded = Arc::clone(&self.bpf);
        let mut bpf = loaded.lock();
        self.check(bpf.as_mut()).map(drop)
    }
    /// Kernel-delete `keys`; Ok only once the kernel holds none of them.
    fn delete(&mut self, maps: &mut Maps, keys: &[BindingKey]) -> Result<()> {
        for key in keys {
            remove_entry(maps, &key.to_map_bytes()).with_context(|| format!("{key:?}"))?;
            self.deadlines.remove(key);
        }
        Ok(())
    }
    fn put(&mut self, maps: &mut Maps, (key, y, until): Binding, flags: u64) -> Result<()> {
        let value = y.to_map_bytes(kernel_deadline(until)?);
        maps.0.insert(key.to_map_bytes(), value, flags)?;
        self.deadlines.insert(key, until);
        Ok(())
    }
}

/// `until` on the kernel's clock. CLOCK_MONOTONIC is read before `Instant::now()`, so the gap
/// between the two reads can only make the kernel deadline earlier than `until`, never later.
fn kernel_deadline(until: Instant) -> Result<u64> {
    let kernel_now = monotonic_now_ns()?;
    let left = until.saturating_duration_since(Instant::now());
    ensure!(!left.is_zero(), "binding expired on entry");
    let deadline = kernel_now.checked_add(u64::try_from(left.as_nanos())?);
    deadline.context("binding deadline past the kernel clock")
}

/// Kernel-delete one entry; Ok only once the kernel no longer holds it.
fn remove_entry(maps: &mut Maps, key: &Key) -> Result<()> {
    let removed = maps.0.remove(key);
    let gone = matches!(maps.0.get(key, 0), Err(MapError::KeyNotFound));
    ensure!(gone, "kernel kept the entry: {removed:?}");
    Ok(())
}

/// Every kernel entry of `session`, whoever wrote it.
fn session_entries(maps: &Maps, session: &[u8; 32]) -> Result<Vec<Key>> {
    let mut held = Vec::new();
    for key in maps.0.keys() {
        held.extend(Some(key?).filter(|k| k[..32] == session[..]));
    }
    Ok(held)
}

/// Write {budget, spent: 0} and require the kernel to read back `budget`.
fn grant(maps: &mut Maps, budget: u64) -> Result<GateAccounting> {
    let acc = account(maps, Some(budget))?;
    ensure!(acc.budget == budget, "bootstrap read {acc:?}");
    Ok(acc)
}

/// Optionally write {budget: grant, spent: 0}, then read that entry and the counters.
fn account(maps: &mut Maps, grant: Option<u64>) -> Result<GateAccounting> {
    if let Some(budget) = grant {
        maps.1.set(0, bootstrap_to_bytes(budget, 0), 0)?;
    }
    let (entry, mut acc) = (maps.1.get(&0, 0)?, GateAccounting::default());
    acc.budget = u64::from_ne_bytes(entry[..8].try_into()?);
    acc.spent = u64::from_ne_bytes(entry[8..].try_into()?);
    for (index, counter) in (0u32..).zip(&mut acc.counters) {
        *counter = maps.2.get(&index, 0)?.iter().sum();
    }
    Ok(acc)
}

impl BindingGate {
    fn run<T>(&self, op: impl FnOnce(&mut Bindings, &mut Maps) -> Result<T>) -> Enforced<T> {
        let mut table = self.table.lock();
        let loaded = Arc::clone(&table.bpf);
        let mut bpf = loaded.lock();
        let mut maps = table.check(bpf.as_mut())?;
        let out = op(&mut table, &mut maps);
        self.wake.notify_all();
        out.map_err(|e| Rejected(format!("{e:#}")))
    }
    /// Adopt a fresh attachment of `bpf`: verified, bootstrap read back {0, 0}, timer running.
    pub(super) fn start(self: &Arc<Self>, att: XdpKernelAttachment, bpf: Loaded) -> Result<()> {
        self.stop();
        let mut table = self.table.lock();
        (table.att, table.bpf) = (Some(att), bpf);
        drop(table);
        let zero = self.run(|_, maps| account(maps, Some(0)))?;
        let read = (zero.budget, zero.spent);
        ensure!(read == (0, 0), "bootstrap read {read:?}");
        let gate = Arc::clone(self);
        let timer = std::thread::Builder::new().name("hm-binding-expiry".into());
        *self.timer.lock() = Some(timer.spawn(move || gate.expire())?);
        Ok(())
    }
    /// The owned timer: deletes each kernel entry at its CLOCK_MONOTONIC deadline.
    fn expire(&self) {
        let halted = |e: &EnforcementError| tracing::error!("binding expiry halted: {e}");
        let mut table = self.table.lock();
        while !table.stop {
            let next = table.deadlines.values().min().copied();
            match next.filter(|_| table.lost.is_none()) {
                Some(at) if at <= Instant::now() => drop(table.sweep().inspect_err(halted)),
                Some(at) => drop(self.wake.wait_until(&mut table, at)),
                None => self.wake.wait(&mut table),
            }
        }
    }
    /// Re-verify against the kernel now; returns the attachment it proved.
    pub fn verify(&self) -> Enforced<XdpKernelAttachment> {
        self.run(|table, _| table.att.clone().ok_or_else(|| anyhow!("detached")))
    }
    /// Admit a new binding until `until`; the kernel refuses a key it already holds.
    pub fn admit(&self, key: BindingKey, y: BindingState, until: Instant) -> Enforced<()> {
        self.run(|table, maps| table.put(maps, (key, y, until), NOEXIST))
    }
    /// Replace `old`: the same key is one kernel write (old or new, never absent); another
    /// key, such as a changed commitment, revokes `old` before it is admitted.
    pub fn replace(&self, old: &BindingKey, new: Binding) -> Enforced<()> {
        self.run(|table, maps| {
            if *old == new.0 {
                return table.put(maps, new, EXIST);
            }
            table.delete(maps, &[*old])?;
            table.put(maps, new, NOEXIST)
        })
    }
    /// Revoke one binding; Ok only once the kernel holds no such entry.
    pub fn revoke(&self, key: &BindingKey) -> Enforced<()> {
        self.run(|table, maps| table.delete(maps, &[*key]))
    }
    /// Revoke every kernel entry of a session, every commitment and direction, whoever wrote
    /// it; Ok only once the kernel holds none. Returns how many entries the kernel held.
    pub fn revoke_session(&self, session: &[u8; 32]) -> Enforced<usize> {
        self.run(|table, maps| {
            let held = session_entries(maps, session)?;
            for key in &held {
                remove_entry(maps, key).context("session entry")?;
            }
            table.deadlines.retain(|k, _| k.session_id != *session);
            let left = session_entries(maps, session)?.len();
            ensure!(left == 0, "kernel still binds the session {left} times");
            Ok(held.len())
        })
    }
    /// Explicitly grant 1..=MAX_BOOTSTRAP_GRANT admissions: budget = units, spent = 0.
    pub fn replenish(&self, units: u64) -> Enforced<GateAccounting> {
        self.run(|_, maps| {
            let range = 1..=MAX_BOOTSTRAP_GRANT;
            ensure!(range.contains(&units), "grant {units} outside {range:?}");
            grant(maps, units)
        })
    }
    /// Withdraw any unspent grant: budget and spent back to 0, so claimless traffic is
    /// denied until the next explicit replenish.
    pub fn withdraw_bootstrap(&self) -> Enforced<GateAccounting> {
        self.run(|_, maps| grant(maps, 0))
    }
    /// Bootstrap entry and counters. Count admissions by HM_CTR_BOOTSTRAP_ADMIT: concurrent
    /// attempts can push `spent` past `budget`; admissions cannot pass it.
    pub fn accounting(&self) -> Enforced<GateAccounting> {
        self.run(|_, maps| account(maps, None))
    }
}

/// Ask the kernel which program the interface runs now (RTM_GETLINK) and require it to be
/// the program this manager holds, with the identity recorded at attach and the ABI v2 maps.
/// Every property is what the kernel reports for a descriptor held here
/// (BPF_OBJ_GET_INFO_BY_FD); nothing is opened by id or read from loader bookkeeping.
fn verify_kernel<'b>(att: &XdpKernelAttachment, bpf: &'b mut aya::Bpf) -> Result<Maps<'b>> {
    let running = netlink_xdp_prog_id(att.ifindex, att.attach_mode)?;
    let held = bpf.program(&att.prog_name);
    let held = held.ok_or_else(|| anyhow!("{} released", att.prog_name))?;
    let prog = program_info(held.fd()?.as_fd())?;
    let ids = (running, prog.id, att.prog_id);
    ensure!(
        ids.0 == ids.2 && ids.1 == ids.2,
        "attached, held, recorded: {ids:?}"
    );
    let name = &att.prog_name.as_bytes()[..att.prog_name.len().min(15)]; // BPF_OBJ_NAME_LEN - 1
    let seen = (prog.prog_type, &prog.name[..], &prog.tag);
    ensure!(
        seen == (att.prog_type, name, &att.prog_tag),
        "program {running} changed: {seen:?}"
    );
    gate_maps(bpf, &prog.map_ids)
}

/// The held gate maps, each as the kernel reports it: name, type, key and value size,
/// max_entries and flags exactly HM_GATE_MAPS, and among the verified program's maps.
fn gate_maps<'b>(bpf: &'b mut aya::Bpf, used: &[u32]) -> Result<Maps<'b>> {
    let mut found: [Option<&mut Map>; 3] = Default::default();
    for (name, map) in bpf.maps_mut() {
        if let Some(i) = HM_GATE_MAPS.iter().position(|m| m.0 == name) {
            found[i] = Some(map);
        }
    }
    let [Some(h), Some(b), Some(s)] = found else {
        bail!("loaded object lacks a gate map");
    };
    let maps: Maps<'b> = (h.try_into()?, b.try_into()?, s.try_into()?);
    let held = [maps.0.map(), maps.1.map(), maps.2.map()];
    for (data, (name, spec)) in held.into_iter().zip(HM_GATE_MAPS) {
        let info = data.info()?;
        let (t, k, v) = (info.map_type(), info.key_size(), info.value_size());
        let props = (t, k, v, info.max_entries(), info.map_flags());
        ensure!(
            (info.name(), props) == (name.as_bytes(), spec),
            "{name} is {props:?}"
        );
        let id = info.id();
        ensure!(used.contains(&id), "{name} {id} is not the program's");
    }
    Ok(maps)
}

/// What the kernel reports for a program descriptor this process holds.
pub(super) struct KernelProgram {
    pub(super) id: u32,
    pub(super) prog_type: u32,
    pub(super) tag: String,
    pub(super) name: Vec<u8>,
    pub(super) map_ids: Vec<u32>,
}

/// BPF_OBJ_GET_INFO_BY_FD on `fd`: struct bpf_prog_info through name[16], with map ids.
pub(super) fn program_info(fd: BorrowedFd<'_>) -> Result<KernelProgram> {
    let mut map_ids = [0u32; 64]; // MAX_USED_MAPS
    let mut info = [0u8; 80]; // type, id, tag[8] .. nr_map_ids @52, map_ids @56, name @64
    info[52..56].copy_from_slice(&64u32.to_ne_bytes());
    info[56..64].copy_from_slice(&(map_ids.as_mut_ptr() as u64).to_ne_bytes());
    let mut attr = [0u8; 16]; // bpf_attr.info: bpf_fd, info_len, info
    attr[..4].copy_from_slice(&fd.as_raw_fd().to_ne_bytes());
    attr[4..8].copy_from_slice(&80u32.to_ne_bytes());
    attr[8..].copy_from_slice(&(info.as_mut_ptr() as u64).to_ne_bytes());
    const BPF_OBJ_GET_INFO_BY_FD: libc::c_long = 15;
    // SAFETY: `attr` points at `info` (80 writable bytes), which points at `map_ids` (64
    // writable u32); both outlive the call and the kernel writes no further than that.
    let rc = unsafe { libc::syscall(libc::SYS_bpf, BPF_OBJ_GET_INFO_BY_FD, attr.as_ptr(), 16) };
    let error = std::io::Error::last_os_error;
    ensure!(rc == 0, "BPF_OBJ_GET_INFO_BY_FD: {}", error());
    let word = |at: usize| u32::from_ne_bytes(info[at..at + 4].try_into().unwrap_or_default());
    let used = word(52) as usize;
    let name = info[64..].split(|b| *b == 0).next().unwrap_or_default();
    ensure!(used <= map_ids.len(), "program uses {used} maps");
    Ok(KernelProgram {
        id: word(4),
        prog_type: word(0),
        tag: format!("{:016x}", u64::from_be_bytes(info[8..16].try_into()?)),
        name: name.to_vec(),
        map_ids: map_ids[..used].to_vec(),
    })
}

/// XDP program id the kernel reports on `ifindex` for `mode` (RTM_GETLINK); 0 when none.
fn netlink_xdp_prog_id(ifindex: u32, mode: XdpAttachMode) -> Result<u32> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let last_os = std::io::Error::last_os_error;
    let kind = libc::SOCK_RAW | libc::SOCK_CLOEXEC;
    // SAFETY: socket(2) with constant arguments; a valid result is owned right below.
    let raw = unsafe { libc::socket(libc::AF_NETLINK, kind, libc::NETLINK_ROUTE) };
    ensure!(raw >= 0, "netlink socket: {}", last_os());
    // SAFETY: `raw` is a fresh descriptor that nothing else owns.
    let sock = unsafe { OwnedFd::from_raw_fd(raw) };
    let mut msg = vec![0u8; 1 << 16]; // nlmsghdr, then ifinfomsg with ifi_index at byte 20
    msg[..4].copy_from_slice(&32u32.to_ne_bytes());
    msg[4..6].copy_from_slice(&libc::RTM_GETLINK.to_ne_bytes());
    msg[6..8].copy_from_slice(&(libc::NLM_F_REQUEST as u16).to_ne_bytes());
    msg[20..24].copy_from_slice(&ifindex.to_ne_bytes());
    // SAFETY: `msg` is valid for 32 bytes to send and for its full length to receive into.
    let sent = unsafe { libc::send(sock.as_raw_fd(), msg.as_ptr().cast(), 32, 0) };
    let got = unsafe { libc::recv(sock.as_raw_fd(), msg.as_mut_ptr().cast(), msg.len(), 0) };
    ensure!(sent == 32 && got >= 32, "netlink: {}", last_os());
    let u32_at = |at: usize| u32::from_ne_bytes(msg[at..at + 4].try_into().unwrap_or_default());
    let reply = (u16::from_ne_bytes([msg[4], msg[5]]), u32_at(20));
    ensure!(
        reply == (libc::RTM_NEWLINK, ifindex),
        "netlink reply {reply:?}"
    );
    let end = (u32_at(0) as usize).min(got as usize);
    let xdp = netlink_attr(&msg, 32, end, libc::IFLA_XDP);
    let kind = [5, 6, 7][mode as usize]; // IFLA_XDP_{DRV,SKB,HW}_PROG_ID
    let prog = xdp.and_then(|(at, end)| netlink_attr(&msg, at, end, kind));
    Ok(prog.map_or(0, |(at, _)| u32_at(at)))
}

/// Payload span of netlink attribute `kind` among the attributes in `msg[at..end]`.
fn netlink_attr(msg: &[u8], mut at: usize, end: usize, kind: u16) -> Option<(usize, usize)> {
    let u16_at = |at: usize| u16::from_ne_bytes([msg[at], msg[at + 1]]);
    while at + 8 <= end && u16_at(at) >= 4 {
        let len = usize::from(u16_at(at));
        if u16_at(at + 2) & 0x3fff == kind {
            return Some((at + 4, (at + len).min(end)));
        }
        at += (len + 3) & !3;
    }
    None
}
