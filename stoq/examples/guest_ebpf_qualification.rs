// Guest-only source-bound STOQ/QUIC eBPF/XDP qualification fixture; no public network or PoS claims.
use anyhow::{anyhow, bail, ensure, Result};
use std::io::{ErrorKind, Read, Write};
use std::net::Ipv6Addr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use stoq::transport::ebpf::{XdpAttachMode, XdpKernelAttachment};
use stoq::transport::{Connection, Endpoint, StoqTransport, Stream, TransportConfig};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

const IO_TIMEOUT: Duration = Duration::from_secs(8);
const CORRUPT_EXCLUDED: [&str; 6] = [
    "conflict",
    "no XDP object",
    "Unknown interface",
    "capability",
    "no bpffs",
    "needs kernel-attach",
];

type EchoTask = JoinHandle<Result<Vec<u8>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StatsSnap {
    passed: u64,
    dropped: u64,
    redirected: u64,
    c9292: u64,
    c9293: u64,
}

fn stage(label: &str) -> Result<()> {
    println!("STOQ_STAGE:{label}");
    std::io::stdout().flush()?;
    let mut release = [0u8; 1];
    std::io::stdin().read_exact(&mut release)?;
    ensure!(release[0] == b'+', "bad stage release");
    Ok(())
}

fn preflight_guest_guard() -> Result<()> {
    ensure!(Path::new("/neg_missing").is_dir(), "missing /neg_missing");
    for f in [
        "/neg_corrupt/target/bpf/hypermesh_xdp.o",
        "/target/bpf/hypermesh_xdp.o",
    ] {
        ensure!(Path::new(f).is_file(), "missing file {f}");
    }
    for p in [
        "/neg_missing/target/bpf/hypermesh_xdp.o",
        "/neg_missing/target/bpf/stoq_xdp.o",
        "/sys/fs/bpf/hypermesh_xdp",
    ] {
        match std::fs::symlink_metadata(p) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
            Ok(_) => bail!("unexpected path {p}"),
        }
    }
    Ok(())
}

fn cfg(port: u16, enable: bool, require: bool, iface: Option<&str>) -> TransportConfig {
    TransportConfig {
        bind_address: Ipv6Addr::LOCALHOST,
        port,
        enable_kernel_acceleration: enable,
        require_kernel_acceleration: require,
        ebpf_interface: iface.map(str::to_owned),
        ..TransportConfig::default()
    }
}

fn req(port: u16, iface: Option<&str>) -> TransportConfig {
    cfg(port, true, true, iface)
}

async fn neg(name: &str, cwd: &str, conf: TransportConfig, want: Option<&str>) -> Result<()> {
    std::env::set_current_dir(cwd)?;
    match StoqTransport::new(conf).await {
        Ok(t) => {
            t.shutdown().await;
            bail!("negative {name} unexpectedly succeeded");
        }
        Err(err) => {
            let full = format!("{err:#}");
            let msg: String = full
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .take(160)
                .collect();
            println!("QUAL_NEG:{name}:{msg}");
            let ok = match want {
                Some(needle) => full.contains(needle),
                None => !CORRUPT_EXCLUDED.iter().any(|s| full.contains(s)),
            };
            ensure!(ok, "negative {name} wrong error: {msg}");
            Ok(())
        }
    }
}

async fn run_fail_closed_negatives() -> Result<()> {
    let conflict = cfg(0, false, true, None);
    neg("disabled_conflict", "/", conflict, Some("conflict")).await?;
    neg(
        "missing_object",
        "/neg_missing",
        req(0, None),
        Some("no XDP object"),
    )
    .await?;
    neg("corrupt_object", "/neg_corrupt", req(0, None), None).await?;
    let bad_if = req(0, Some("nonexistent0"));
    neg("unknown_interface", "/", bad_if, Some("Unknown interface")).await?;
    println!("QUAL_FAIL_CLOSED_NEG:PASS");
    Ok(())
}

fn snapshot(s: &StoqTransport) -> Result<StatsSnap> {
    let st = s.xdp_kernel_stats()?;
    Ok(StatsSnap {
        passed: st.packets_passed,
        dropped: st.packets_dropped,
        redirected: st.packets_redirected,
        c9292: s.xdp_connection_map_packets(9292)?,
        c9293: s.xdp_connection_map_packets(9293)?,
    })
}

fn log_snap(label: &str, n: StatsSnap) {
    println!(
        "QUAL_STATS:{label}:passed={}:dropped={}:redirected={}:c9292={}:c9293={}",
        n.passed, n.dropped, n.redirected, n.c9292, n.c9293
    );
}

fn snap_stage(
    s: &StoqTransport,
    lbl: &str,
    ok: impl FnOnce(StatsSnap) -> bool,
) -> Result<StatsSnap> {
    let n = snapshot(s)?;
    ensure!(ok(n), "bad {lbl} stats: {n:?}");
    log_snap(lbl, n);
    stage(lbl)?;
    Ok(n)
}

fn spawn_echo(server: &Arc<StoqTransport>) -> EchoTask {
    let srv = Arc::clone(server);
    tokio::spawn(async move {
        let conn = srv.accept().await?;
        let mut stream = conn.accept_stream().await?;
        let data = stream.receive().await?;
        stream.send(&data).await?;
        Ok(data.to_vec())
    })
}

async fn dial(client: &StoqTransport, port: u16) -> Result<Arc<Connection>> {
    let ep = Endpoint::new(Ipv6Addr::LOCALHOST, port);
    timeout(IO_TIMEOUT, client.connect(&ep)).await?
}

async fn echo_payload(conn: &Connection, task: EchoTask, tag: &str) -> Result<Stream> {
    let mut stream = conn.open_stream().await?;
    let mut payload = b"fresh-guest-stoq-payload:".to_vec();
    payload.extend_from_slice(&rand::random::<[u8; 16]>());
    stream.send(&payload).await?;
    let echoed = timeout(IO_TIMEOUT, stream.receive()).await??;
    let accepted = timeout(IO_TIMEOUT, task).await???;
    ensure!(
        echoed.as_ref() == payload && accepted == payload,
        "mismatch"
    );
    let hash = blake3::hash(&payload);
    println!("STOQ_ROUNDTRIP:{tag}:bytes={}:blake3={hash}", payload.len());
    Ok(stream)
}

async fn quiesce_9292(server: &StoqTransport) -> Result<StatsSnap> {
    let mut prev = snapshot(server)?;
    ensure!(prev.c9293 == 0, "c9293 before quiesce: {prev:?}");
    for _ in 0..20 {
        sleep(Duration::from_millis(100)).await;
        let cur = snapshot(server)?;
        ensure!(cur.c9293 == 0, "c9293 during quiesce: {cur:?}");
        if cur == prev {
            log_snap("ON_QUIESCED", cur);
            return Ok(cur);
        }
        prev = cur;
    }
    bail!(":9292 did not quiesce within 2s (last={prev:?})")
}

fn verify_attachment(s: &StoqTransport) -> Result<XdpKernelAttachment> {
    let a = s
        .xdp_kernel_attachment()
        .ok_or_else(|| anyhow!("no attach"))?;
    let ok = a.prog_id > 0
        && a.prog_type == 6
        && a.interface == "lo"
        && a.ifindex > 0
        && a.attach_mode == XdpAttachMode::Generic
        && a.prog_name == "hypermesh_xdp_filter"
        && !a.map_ids.is_empty();
    ensure!(ok, "invalid attachment: {a:?}");
    println!(
        "QUAL_ATTACH:prog_id={}:prog_type={}:prog_tag={}:prog_name={}:iface={}:ifindex={}:mode=Generic:obj={}:map_ids={:?}",
        a.prog_id, a.prog_type, a.prog_tag, a.prog_name,
        a.interface, a.ifindex, a.object_path.display(), a.map_ids
    );
    Ok(a)
}

async fn run_positive_9292(s: &Arc<StoqTransport>) -> Result<StatsSnap> {
    let task = spawn_echo(s);
    let cli = StoqTransport::new(cfg(0, false, false, None)).await?;
    let conn = dial(&cli, 9292).await?;
    let h = snap_stage(s, "ON_HANDSHAKE", |n| {
        n.passed > 0 && n.c9292 > 0 && n.c9293 == 0
    })?;
    let stream = echo_payload(&conn, task, "ON").await?;
    let p = snap_stage(s, "ON_PAYLOAD", |n| {
        n.passed > h.passed && n.c9292 > h.c9292 && n.c9293 == 0
    })?;
    drop(stream);
    drop(conn);
    cli.shutdown().await;
    let q = quiesce_9292(s).await?;
    let mono = q.passed >= p.passed && q.c9292 >= p.c9292;
    ensure!(mono, "non-monotonic quiesce: {q:?}");
    Ok(q)
}

async fn run_neg_control_9293(
    s: &StoqTransport,
    a: &XdpKernelAttachment,
    q: StatsSnap,
) -> Result<()> {
    ensure!(s.xdp_kernel_attachment().as_ref() == Some(a), "lost XDP");
    let ctrl_srv = Arc::new(StoqTransport::new(cfg(9293, false, false, None)).await?);
    let task = spawn_echo(&ctrl_srv);
    let ctrl_cli = StoqTransport::new(cfg(0, false, false, None)).await?;
    let conn = dial(&ctrl_cli, 9293).await?;
    snap_stage(s, "OFF_HANDSHAKE", |n| n == q && n.c9293 == 0)?;
    let stream = echo_payload(&conn, task, "OFF").await?;
    ensure!(s.xdp_kernel_attachment().as_ref() == Some(a), "lost XDP");
    snap_stage(s, "OFF_PAYLOAD", |n| n == q && n.c9293 == 0)?;
    drop(stream);
    drop(conn);
    ctrl_cli.shutdown().await;
    ctrl_srv.shutdown().await;
    println!("QUAL_NEG_CONTROL:PASS");
    Ok(())
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    preflight_guest_guard()?;
    run_fail_closed_negatives().await?;
    std::env::set_current_dir("/")?;
    let s = Arc::new(StoqTransport::new(req(9292, None)).await?);
    let att = verify_attachment(&s)?;
    stage(&format!("ATTACHED:{}:{}", att.prog_id, att.ifindex))?;
    let baseline = run_positive_9292(&s).await?;
    run_neg_control_9293(&s, &att, baseline).await?;
    s.detach_xdp_interface("nonexistent0")?;
    ensure!(s.xdp_kernel_attachment().as_ref() == Some(&att), "leaked");
    println!("QUAL_DETACH_ISOLATION:PASS");
    s.detach_xdp_interface("lo")?;
    ensure!(s.xdp_kernel_attachment().is_none(), "still attached");
    ensure!(s.xdp_kernel_stats().is_err(), "stats still ok");
    ensure!(s.xdp_connection_map_packets(9292).is_err(), "map ok");
    stage("DETACHED")?;
    s.shutdown().await;
    println!("STOQ_RESULT:PASS");
    std::io::stdout().flush()?;
    Ok(())
}
