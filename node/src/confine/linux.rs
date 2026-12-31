// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Landlock for files, seccomp for everything else that a program asks the kernel for.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use landlock::{
    path_beneath_rules, Access, AccessFs, Ruleset, RulesetAttr, RulesetCreatedAttr, RulesetStatus,
    Scope, ABI,
};
#[cfg(target_arch = "x86_64")]
use seccompiler::sock_filter;
use seccompiler::{
    apply_filter, apply_filter_all_threads, BpfProgram, SeccompAction, SeccompCmpArgLen as Len,
    SeccompCmpOp as Is, SeccompCondition, SeccompFilter, SeccompRule,
};

use super::{Held, Places};

/// What is asked for. An older kernel does what it knows of it.
const NEWEST: ABI = ABI::V9;

/// Newer calls than `libc` knows, with one number everywhere.
const SETXATTRAT: i64 = 463;
const REMOVEXATTRAT: i64 = 466;
const FILE_SETATTR: i64 = 469;

/// What the system tells everybody: names and certificates, the hardware, chance.
const READ: [&str; 8] = [
    "/etc",
    "/proc",
    "/sys",
    "/dev/urandom",
    "/dev/random",
    "/usr/share/zoneinfo",
    "/usr/share/ca-certificates",
    "/usr/lib/os-release",
];

pub(super) fn hold(places: &Places) -> Result<Held> {
    // The files first: what follows forbids nothing that this needs.
    let files = confine_files(places).context("the kernel's Landlock")?;
    let calls = || {
        #[cfg(target_arch = "x86_64")]
        no_second_numbers()?;
        apply_filter(&filter(never()?, libc::EPERM)?)?;
        // Its flags are out of a filter's sight. Told that there is no such call, everybody makes
        // threads with the older one, which `never` lets do that and no more.
        let clone3 = Rules::from([(libc::SYS_clone3, Vec::new())]);
        anyhow::Ok(apply_filter(&filter(clone3, libc::ENOSYS)?)?)
    };
    calls().context("the kernel's seccomp")?;
    Ok(files)
}

fn confine_files(places: &Places) -> Result<Held> {
    let read = AccessFs::ReadFile | AccessFs::ReadDir;
    let own = read
        | AccessFs::WriteFile
        | AccessFs::Truncate
        | AccessFs::MakeDir
        | AccessFs::MakeReg
        | AccessFs::Refer
        | AccessFs::RemoveDir
        | AccessFs::RemoveFile;
    let (ours, shared): (Vec<_>, Vec<_>) = places.sockets.iter().partition(|f| is_ours(f));
    let outside = READ.iter().map(PathBuf::from).chain(resolver());
    let status = Ruleset::default()
        .handle_access(AccessFs::from_all(NEWEST))?
        .scope(Scope::from_all(NEWEST))?
        .create()?
        .add_rules(path_beneath_rules([&places.data], own))?
        .add_rules(path_beneath_rules(counts(), own))?
        .add_rules(path_beneath_rules(
            ours,
            AccessFs::MakeSock | AccessFs::RemoveFile,
        ))?
        .add_rules(path_beneath_rules(shared, AccessFs::MakeSock))?
        .add_rules(path_beneath_rules(outside, read))?
        .add_rules(path_beneath_rules(&places.read, read))?
        .add_rules(path_beneath_rules(
            ["/dev/null"],
            read | AccessFs::WriteFile,
        ))?
        .restrict_self()?;
    Ok(match status.ruleset {
        RulesetStatus::FullyEnforced => Held::Fully,
        RulesetStatus::PartiallyEnforced => Held::Partly,
        _ => Held::Not,
    })
}

/// Where a program built to count its lines (`tests/e2e/coverage.sh`) writes them when it ends. No
/// other build has such a folder.
fn counts() -> Option<PathBuf> {
    #[cfg(coverage)]
    if let Some(file) = std::env::var_os("LLVM_PROFILE_FILE") {
        return Path::new(&file).parent().map(Path::to_path_buf);
    }
    None
}

/// Whether a folder has nothing in it but what is the node's. One given in `HYPERMESH_SOCK` can be
/// the user's home.
fn is_ours(folder: &Path) -> bool {
    let name = folder.file_name().and_then(|name| name.to_str());
    matches!(name, Some("hypermesh" | ".hypermesh"))
}

/// The folder in which a resolver manager keeps the real `resolv.conf`, which it replaces when the
/// network changes.
fn resolver() -> Option<PathBuf> {
    let file = std::fs::canonicalize("/etc/resolv.conf").ok()?;
    let folder = file.parent()?;
    let is_deep = folder.components().count() > 2; // Not all of /run.
    Some(if is_deep { folder.to_path_buf() } else { file })
}

type Rules = BTreeMap<i64, Vec<SeccompRule>>;

/// Calls that a node never makes, and with them the ways around the limits on its files.
fn never() -> Result<Rules> {
    let always = [
        // Other programs
        libc::SYS_execve,
        libc::SYS_execveat,
        // Other processes, and this one's memory from outside
        libc::SYS_ptrace,
        libc::SYS_process_vm_readv,
        libc::SYS_process_vm_writev,
        libc::SYS_kill,
        libc::SYS_pidfd_send_signal,
        libc::SYS_pidfd_getfd,
        libc::SYS_rt_sigqueueinfo,
        // Rights of files anywhere, which Landlock leaves alone. The node sets them where it has
        // the file open.
        libc::SYS_fchmodat,
        libc::SYS_fchmodat2,
        libc::SYS_fchownat,
        libc::SYS_setxattr,
        libc::SYS_lsetxattr,
        libc::SYS_removexattr,
        libc::SYS_lremovexattr,
        libc::SYS_truncate,
        SETXATTRAT,
        REMOVEXATTRAT,
        FILE_SETATTR,
        // Requests that this filter would not see
        libc::SYS_io_uring_setup,
        // Corners of the kernel that others broke into it through
        libc::SYS_bpf,
        libc::SYS_perf_event_open,
        libc::SYS_userfaultfd,
        libc::SYS_add_key,
        libc::SYS_request_key,
        libc::SYS_keyctl,
        libc::SYS_unshare,
        libc::SYS_setns,
        libc::SYS_mount,
        libc::SYS_umount2,
        libc::SYS_fsopen,
        libc::SYS_open_tree,
        libc::SYS_move_mount,
        libc::SYS_chroot,
        libc::SYS_pivot_root,
        libc::SYS_open_by_handle_at,
    ];
    let mut rules: Rules = always.into_iter().map(|call| (call, Vec::new())).collect();
    #[cfg(target_arch = "x86_64")]
    rules.extend(
        [
            libc::SYS_chmod,
            libc::SYS_chown,
            libc::SYS_lchown,
            libc::SYS_fork,
            libc::SYS_vfork,
        ]
        .map(|call| (call, Vec::new())),
    );
    let no_thread =
        SeccompCondition::new(0, Len::Qword, Is::MaskedEq(libc::CLONE_THREAD as u64), 0)?;
    rules.insert(libc::SYS_clone, vec![rule(vec![no_thread])?]);

    // Its own network is QUIC, over UDP. The rest of these is for the resolver, for its own socket
    // and to hear of changed links. A connection over TCP would lead to whatever else runs here or
    // in the user's home.
    let mut sockets = Vec::new();
    for family in [libc::AF_INET, libc::AF_INET6] {
        for kind in [libc::SOCK_STREAM, libc::SOCK_RAW, libc::SOCK_SEQPACKET] {
            sockets.push(rule(vec![is(0, family)?, is_kind(kind)?])?);
        }
    }
    let other_than_links = argument(2, Is::Ne, libc::NETLINK_ROUTE)?;
    sockets.push(rule(vec![is(0, libc::AF_NETLINK)?, other_than_links])?);
    let known = [
        libc::AF_UNIX,
        libc::AF_INET,
        libc::AF_INET6,
        libc::AF_NETLINK,
    ];
    let of_no_known = known.map(|family| argument(0, Is::Ne, family));
    sockets.push(rule(of_no_known.into_iter().collect::<Result<_>>()?)?);
    rules.insert(libc::SYS_socket, sockets);
    // Such a pair could be turned to somebody else's socket later. One of streams could not.
    let kinds = [libc::SOCK_DGRAM, libc::SOCK_RAW, libc::SOCK_SEQPACKET];
    let pairs = kinds.map(|kind| rule(vec![is_kind(kind)?]));
    let pairs = pairs.into_iter().collect::<Result<_>>()?;
    rules.insert(libc::SYS_socketpair, pairs);
    Ok(rules)
}

/// Reach nobody else's socket on this machine.
pub(super) fn no_more_sockets() -> Result<()> {
    let local = rule(vec![is(0, libc::AF_UNIX)?])?;
    let rules = Rules::from([(libc::SYS_socket, vec![local])]);
    Ok(apply_filter_all_threads(&filter(rules, libc::EPERM)?)?)
}

fn rule(all_of: Vec<SeccompCondition>) -> Result<SeccompRule> {
    Ok(SeccompRule::new(all_of)?)
}

fn argument(number: u8, is: Is, value: i32) -> Result<SeccompCondition> {
    Ok(SeccompCondition::new(number, Len::Dword, is, value as u64)?)
}

fn is(number: u8, value: i32) -> Result<SeccompCondition> {
    argument(number, Is::Eq, value)
}

/// The kind of a socket, whose number has flags in it as well.
fn is_kind(kind: i32) -> Result<SeccompCondition> {
    argument(1, Is::MaskedEq(0xf), kind)
}

/// What the kernel runs before every call: those in `rules` it answers with `error`.
fn filter(rules: Rules, error: i32) -> Result<BpfProgram> {
    let refuse = SeccompAction::Errno(error as u32);
    let here = std::env::consts::ARCH.try_into()?;
    let filter = SeccompFilter::new(rules, SeccompAction::Allow, refuse, here)?;
    Ok(filter.try_into()?)
}

/// The same calls have a second set of numbers on x86-64, which [`filter`] does not know. No program
/// of ours uses them.
#[cfg(target_arch = "x86_64")]
fn no_second_numbers() -> Result<()> {
    const X32: u32 = 0x4000_0000;
    let step = |code: u32, jt, jf, k| sock_filter {
        code: code as u16,
        jt,
        jf,
        k,
    };
    let answer = libc::BPF_RET | libc::BPF_K;
    let program = [
        step(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, 0, 0, 0),
        step(libc::BPF_JMP | libc::BPF_JGE | libc::BPF_K, 0, 1, X32),
        step(answer, 0, 0, libc::SECCOMP_RET_ERRNO | libc::EPERM as u32),
        step(answer, 0, 0, libc::SECCOMP_RET_ALLOW),
    ];
    Ok(apply_filter(&program)?)
}
