// Guest-only: the binding admission lifecycle through the production loader, on real packets.
use anyhow::{anyhow, ensure, Result};
use hypermesh_ebpf::xdp::{
    BindingGate, BindingKey as Key, BindingState as Point, EnforcementError,
};
use hypermesh_ebpf::xdp::{HM_CTR_BOOTSTRAP_ADMIT as ADMIT, HM_CTR_BOOTSTRAP_DENY as DENY};
use hypermesh_ebpf::xdp::{
    HM_CTR_CONTEXT as CTX, HM_CTR_DEVIATION as DEV, HM_CTR_EQUILIBRIUM as EQ,
};
use hypermesh_ebpf::{EbpfConfig, EbpfError, HyperMeshEbpf, XdpAttachMode::Generic};
use hypermesh_lib::authz::Direction::{
    self, InitiatorToResponder as I2R, ResponderToInitiator as R2I,
};
use std::io::{ErrorKind, Read, Write};
use std::{collections::HashSet, net::UdpSocket, thread::sleep, time::Duration, time::Instant};

const OBJ: &str = "target/bpf/hypermesh_xdp.o";
type Claim = Option<(Key, Point)>;
struct Guest(HyperMeshEbpf, UdpSocket, UdpSocket, u32);

fn key(session: u8, commitment: u8, direction: Direction) -> Key {
    let (session_id, commitment) = ([session; 32], [commitment; 32]);
    Key {
        session_id,
        commitment,
        direction,
    }
}
fn y(epoch: u64, re: i32, im: i32) -> Point {
    Point { epoch, re, im }
}
fn later(ms: u64) -> Instant {
    Instant::now() + Duration::from_millis(ms)
}
fn stage(label: &str) -> Result<()> {
    println!("ADMIT_STAGE:{label}");
    std::io::stdout().flush()?;
    let mut release = [0u8; 1];
    std::io::stdin().read_exact(&mut release)?;
    ensure!(release == *b"+", "bad stage release");
    Ok(())
}

impl Guest {
    fn gate(&self) -> Result<&BindingGate> {
        Ok(self.0.xdp_binding_gate()?)
    }
    fn counters(&self) -> Result<[u64; 6]> {
        Ok(self.gate()?.accounting()?.counters)
    }
    /// One real UDP packet to [::1]:9292, a claim or claimless; true when it arrives intact.
    fn send(&mut self, claim: Claim) -> Result<bool> {
        self.3 += 1;
        let mut payload = claim.map_or(b"claimless".to_vec(), |(k, x)| x.to_claim(&k).to_vec());
        payload.extend_from_slice(&self.3.to_be_bytes());
        self.1.send_to(&payload, "[::1]:9292")?;
        let mut buf = [0u8; 256];
        match self.2.recv(&mut buf) {
            Ok(n) => Ok(buf[..n] == payload),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
    /// The packet must be delivered iff `pass` and move exactly one counter, `ctr`, by one.
    fn expect(&mut self, label: &str, claim: Claim, pass: bool, ctr: usize) -> Result<()> {
        let before = self.counters()?;
        let delivered = self.send(claim)?;
        let moved: Vec<u64> = self
            .counters()?
            .iter()
            .zip(before)
            .map(|(a, b)| a - b)
            .collect();
        let ok = delivered == pass && moved.iter().sum::<u64>() == 1 && moved[ctr] == 1;
        println!("ADMIT_PACKET:{label}:delivered={delivered}:ctr={ctr}:moved={moved:?}:ok={ok}");
        ensure!(ok, "{label}");
        Ok(())
    }
}

fn not_attached(g: &Guest) -> bool {
    matches!(
        g.0.xdp_binding_gate(),
        Err(EbpfError::Enforcement(EnforcementError::NotAttached))
    )
}

fn attach(g: &mut Guest) -> Result<()> {
    let att = g.0.attach_xdp_strict("lo", Generic, OBJ.as_ref())?;
    let acc = g.gate()?.accounting()?;
    ensure!(
        g.gate()?.verify()? == att && (acc.budget, acc.spent) == (0, 0),
        "{acc:?}"
    );
    println!(
        "ADMIT_ATTACH:prog_id={}:tag={}:bootstrap={acc:?}",
        att.prog_id, att.prog_tag
    );
    stage(&format!("ATTACHED:{}:{}", att.prog_id, att.ifindex))
}

fn item_a(g: &mut Guest) -> Result<()> {
    let (before, open) = (not_attached(g), g.send(None)?);
    attach(g)?;
    g.expect("a_claimless", None, false, DENY)?;
    ensure!(before && open, "a: unattached={before} delivered={open}");
    println!("ADMIT_ITEM:a:PASS:unattached_fail_closed={before}:unattached_delivered={open}");
    Ok(())
}

fn item_b(g: &mut Guest) -> Result<()> {
    let (k1, k2, hour) = (key(0xB1, 0xC1, I2R), key(0xB1, 0xC2, I2R), later(3_600_000));
    g.expect("b_unbound", Some((k1, y(42, 3, 4))), false, CTX)?;
    g.gate()?.admit(k1, y(42, 3, -4), hour)?;
    let again = g.gate()?.admit(k1, y(42, 3, -4), hour);
    g.expect("b_admitted", Some((k1, y(42, 3, 4))), true, EQ)?;
    g.gate()?.replace(&k1, (k1, y(43, 6, -8), hour))?;
    g.expect("b_replaced_old", Some((k1, y(42, 3, 4))), false, CTX)?;
    g.expect("b_replaced_new", Some((k1, y(43, 6, 8))), true, EQ)?;
    g.gate()?.replace(&k1, (k2, y(44, 3, -4), hour))?;
    g.expect("b_recommitted_old", Some((k1, y(43, 6, 8))), false, CTX)?;
    g.expect("b_recommitted_new", Some((k2, y(44, 3, 4))), true, EQ)?;
    g.expect(
        "b_unknown_key",
        Some((key(0xB1, 0xC9, I2R), y(44, 3, 4))),
        false,
        CTX,
    )?;
    ensure!(
        matches!(again, Err(EnforcementError::Rejected(_))),
        "b: {again:?}"
    );
    println!("ADMIT_ITEM:b:PASS:duplicate_admit={again:?}");
    Ok(())
}

fn item_c(g: &mut Guest) -> Result<()> {
    let (grant, threads, each) = (16u64, 4u8, 40u8);
    let bounds = [0, 65].map(|units| g.gate().map(|gate| gate.replenish(units).is_err()));
    let (c0, acc) = (g.counters()?, g.gate()?.replenish(grant)?);
    let flood = |t: u8| -> Result<()> {
        let tx = UdpSocket::bind("[::1]:0")?;
        (0..each).try_for_each(|i| tx.send_to(&[b'f', t, i], "[::1]:9292").map(drop))?;
        Ok(())
    };
    std::thread::scope(|s| {
        let senders: Vec<_> = (0..threads).map(|t| s.spawn(move || flood(t))).collect();
        senders
            .into_iter()
            .try_for_each(|h| h.join().map_err(|_| anyhow!("sender panicked"))?)
    })?;
    let (mut delivered, mut buf) = (0u64, [0u8; 64]);
    while g.2.recv(&mut buf).is_ok() {
        delivered += 1;
    }
    let (c1, spent) = (g.counters()?, g.gate()?.accounting()?.spent);
    let (admitted, denied) = (c1[ADMIT] - c0[ADMIT], c1[DENY] - c0[DENY]);
    let sent = u64::from(threads) * u64::from(each);
    println!("ADMIT_ITEM:c:grant={grant}:sent={sent}:delivered={delivered}:admit_delta={admitted}:deny_delta={denied}:spent={spent}:bounds_rejected={bounds:?}");
    ensure!(
        acc.budget == grant && delivered == grant && admitted == grant,
        "c"
    );
    ensure!(
        denied == sent - grant && bounds.iter().all(|b| matches!(b, Ok(true))),
        "c"
    );
    println!("ADMIT_ITEM:c:PASS");
    Ok(())
}

fn item_i(g: &mut Guest) -> Result<()> {
    g.gate()?.replenish(4)?;
    g.expect("i_granted", None, true, ADMIT)?;
    let before = g.gate()?.accounting()?;
    let withdrawn = g.gate()?.withdraw_bootstrap()?;
    g.expect("i_withdrawn", None, false, DENY)?;
    let after = g.gate()?.accounting()?;
    let reads = [before, withdrawn, after].map(|a| (a.budget, a.spent));
    println!("ADMIT_ITEM:i:before_withdrawn_after={reads:?}");
    ensure!(reads == [(4, 1), (0, 0), (0, 0)], "i");
    println!("ADMIT_ITEM:i:PASS");
    Ok(())
}

fn item_d(g: &mut Guest) -> Result<(Key, Point)> {
    let (ka, kb, hour) = (key(0xD1, 0xC3, I2R), key(0xD2, 0xC3, I2R), later(3_600_000));
    let (xa, xb) = (y(7, 3, 4), y(7, 5, 12));
    g.gate()?.admit(ka, y(7, 3, -4), hour)?;
    g.gate()?.admit(kb, y(7, 5, -12), hour)?;
    g.expect("d_a_own", Some((ka, xa)), true, EQ)?;
    g.expect("d_b_own", Some((kb, xb)), true, EQ)?;
    g.expect("d_a_claim_on_b", Some((kb, xa)), false, DEV)?;
    g.expect("d_b_claim_on_a", Some((ka, xb)), false, DEV)?;
    g.gate()?.revoke(&ka)?;
    g.expect("d_a_revoked", Some((ka, xa)), false, CTX)?;
    g.expect("d_b_unaffected", Some((kb, xb)), true, EQ)?;
    println!("ADMIT_ITEM:d:PASS");
    Ok((kb, xb))
}

fn item_e(g: &mut Guest, (kb, xb): (Key, Point)) -> Result<()> {
    let (ke, xe) = (key(0xE1, 0xC4, R2I), y(9, 8, 15));
    g.gate()?.admit(ke, y(9, 8, -15), later(1500))?;
    let c0 = g.counters()?;
    let before = g.send(Some((ke, xe)))?;
    let c1 = g.counters()?;
    sleep(Duration::from_millis(1800)); // no lifecycle call until the packets below
    let (after, other) = (g.send(Some((ke, xe)))?, g.send(Some((kb, xb)))?);
    let c2 = g.counters()?;
    let deltas = (c1[EQ] - c0[EQ], c2[CTX] - c1[CTX], c2[EQ] - c1[EQ]);
    println!(
        "ADMIT_ITEM:e:before={before}:after={after}:other_session={other}:eq_ctx_eq={deltas:?}"
    );
    ensure!(before && !after && other && deltas == (1, 1, 1), "e");
    println!("ADMIT_ITEM:e:PASS");
    Ok(())
}

/// Expiry boundary: per round the valid claim, numbered, goes out back to back across a 300 ms
/// deadline for 5 ms past it, no lifecycle call in between, each send time taken before its send
/// and no send waiting on an earlier drop. Security: nothing sent at or after the deadline
/// arrives. Liveness: something arrives, and nothing sent over 2 ms before the deadline drops.
fn item_j(g: &mut Guest) -> Result<()> {
    let ns = |t: Instant, until: Instant| match t.checked_duration_since(until) {
        Some(after) => after.as_nanos() as i64,
        None => -((until - t).as_nanos() as i64),
    };
    for round in 0..6u8 {
        let (k, c0) = (key(0xE2, round, I2R), g.counters()?);
        let claim = y(12, 8, 15).to_claim(&k);
        let (mut sent, mut hit) = (Vec::new(), HashSet::new());
        let until = later(300);
        g.gate()?.admit(k, y(12, 8, -15), until)?;
        g.2.set_nonblocking(true)?;
        while sent.last().is_none_or(|&t| t < 5_000_000) {
            let numbered = [&claim[..], &(sent.len() as u32).to_be_bytes()].concat();
            sent.push(ns(Instant::now(), until));
            g.1.send_to(&numbered, "[::1]:9292")?;
            drain(&g.2, &claim, &mut hit);
        }
        g.2.set_nonblocking(false)?; // stragglers, until the 200 ms read timeout
        drain(&g.2, &claim, &mut hit);
        let c1 = g.counters()?;
        let delivered: Vec<i64> = hit.iter().map(|&i| sent[i]).collect();
        let dropped = (0..sent.len()).filter(|i| !hit.contains(i));
        let first_drop = dropped.map(|i| sent[i]).min();
        let (latest, eq, ctx) = (delivered.iter().max(), c1[EQ] - c0[EQ], c1[CTX] - c0[CTX]);
        let post = sent.iter().filter(|&&t| t >= 0).count();
        let secure = delivered.iter().all(|&t| t < 0);
        let live = latest.is_some() && first_drop.is_some_and(|t| t >= -2_000_000);
        let n = delivered.len() as u64;
        let counted = (eq, ctx) == (n, sent.len() as u64 - n);
        println!("ADMIT_BOUNDARY:round={round}:sent={}:sent_at_or_after={post}:delivered={n}:latest_delivered_ns={latest:?}:first_dropped_ns={first_drop:?}:eq={eq}:ctx={ctx}:secure={secure}:live={live}", sent.len());
        ensure!(secure && live && counted, "j: round {round}");
    }
    println!("ADMIT_ITEM:j:PASS");
    Ok(())
}

/// Record the number of every intact copy of `claim` waiting on `rx`.
fn drain(rx: &UdpSocket, claim: &[u8], hit: &mut HashSet<usize>) {
    let mut buf = [0u8; 256];
    while let Ok(n) = rx.recv(&mut buf) {
        let number = buf[..n].strip_prefix(claim).and_then(|s| s.try_into().ok());
        hit.extend(number.map(|s| u32::from_be_bytes(s) as usize));
    }
}

fn item_f(g: &mut Guest, (kb, xb): (Key, Point)) -> Result<()> {
    g.expect("f_single_before", Some((kb, xb)), true, EQ)?;
    g.gate()?.revoke(&kb)?;
    g.expect("f_single_after", Some((kb, xb)), false, CTX)?;
    let keys = [
        key(0xF1, 0xC5, I2R),
        key(0xF1, 0xC5, R2I),
        key(0xF1, 0xC6, I2R),
        key(0xF1, 0xC8, I2R), // written by the root witness at FOREIGN, never by this process
    ];
    for k in keys[..3].iter().copied() {
        g.gate()?.admit(k, y(11, 3, -4), later(3_600_000))?;
        g.expect("f_session_before", Some((k, y(11, 3, 4))), true, EQ)?;
    }
    stage("FOREIGN")?;
    g.expect("f_foreign_before", Some((keys[3], y(11, 3, 4))), true, EQ)?;
    let revoked = g.gate()?.revoke_session(&[0xF1; 32])?;
    for k in keys {
        g.expect("f_session_after", Some((k, y(11, 3, 4))), false, CTX)?;
    }
    stage("SESSION_CLEARED")?;
    ensure!(revoked == 4, "f: revoked {revoked}");
    println!("ADMIT_ITEM:f:PASS:session_revoked={revoked}");
    Ok(())
}

fn item_g(g: &mut Guest) -> Result<()> {
    g.expect("g_before", None, false, DENY)?;
    stage("DETACH_OOB")?;
    let (gate, k) = (g.gate()?, key(0x61, 0xC7, I2R));
    let refused = [
        gate.verify().err(),
        gate.admit(k, y(1, 3, -4), later(60_000)).err(),
        gate.replace(&k, (k, y(2, 3, -4), later(60_000))).err(),
        gate.replenish(1).err(),
        gate.withdraw_bootstrap().err(),
        gate.revoke(&k).err(),
        gate.revoke_session(&k.session_id).err(),
        gate.accounting().err(),
        gate.verify().err(),
    ];
    let lost = refused
        .iter()
        .all(|e| matches!(e, Some(EnforcementError::Lost(_))));
    let open = g.send(None)?;
    println!(
        "ADMIT_ITEM:g:lost={lost}:claimless_delivered={open}:errors={:?}",
        refused[0]
    );
    ensure!(lost && open, "g");
    println!("ADMIT_ITEM:g:PASS");
    Ok(())
}

fn item_h(g: &mut Guest) -> Result<()> {
    g.0.detach_xdp_interface("lo")?;
    attach(g)?;
    g.expect("h_attached", None, false, DENY)?;
    g.0.detach_xdp_interface("lo")?;
    let (gone, open) = (not_attached(g), g.send(None)?);
    ensure!(gone && open && g.0.xdp_kernel_attachment().is_none(), "h");
    stage("DETACHED")?;
    println!("ADMIT_ITEM:h:PASS:not_attached={gone}:claimless_delivered={open}");
    Ok(())
}

fn main() -> Result<()> {
    let rx = UdpSocket::bind("[::1]:9292")?;
    rx.set_read_timeout(Some(Duration::from_millis(200)))?;
    let ebpf = HyperMeshEbpf::new(EbpfConfig::default())?;
    let mut g = Guest(ebpf, UdpSocket::bind("[::1]:0")?, rx, 0);
    item_a(&mut g)?;
    item_b(&mut g)?;
    item_c(&mut g)?;
    item_i(&mut g)?;
    let kept = item_d(&mut g)?;
    item_e(&mut g, kept)?;
    item_j(&mut g)?;
    item_f(&mut g, kept)?;
    item_g(&mut g)?;
    item_h(&mut g)?;
    println!("ADMIT_RESULT:PASS");
    Ok(())
}
