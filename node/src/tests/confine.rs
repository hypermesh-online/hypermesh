use std::io::{Read, Write};
use std::os::unix::net::{UnixDatagram, UnixListener};
use std::os::unix::process::CommandExt;
use std::process::Command;

use super::*;

/// Set in the process that is confined: what it gives up it does not get back, so it cannot be the
/// one with the other tests.
const INSIDE: &str = "CONFINED_TEST_FOLDER";

#[test]
fn a_confined_node_has_its_folder_and_no_more() {
    let work = tempfile::tempdir().expect("test: folder");
    for folder in ["data", "run", "settings"] {
        std::fs::create_dir(work.path().join(folder)).expect("test: folder");
    }
    std::fs::write(work.path().join("diary"), "mine").expect("test: file");
    std::fs::write(work.path().join("settings/config.toml"), "x").expect("test: file");
    let _other = UnixListener::bind(work.path().join("other.sock")).expect("test: a socket");
    let _tcp = std::net::TcpListener::bind("[::1]:0").expect("test: a port");
    let port = _tcp.local_addr().expect("test: a port").port();
    let inside = Command::new(std::env::current_exe().expect("test: this program"))
        .args([
            "--exact",
            "confine::tests::inside",
            "--ignored",
            "--nocapture",
        ])
        .env(INSIDE, work.path())
        .env("CONFINED_TEST_PORT", port.to_string())
        .env("CONFINED_TEST_SECRET", "of another process")
        .output()
        .expect("test: run");
    let said = String::from_utf8_lossy(&inside.stderr);
    assert!(inside.status.success(), "{said}");
    assert!(said.contains("confined, and tried"), "{said}");
    let diary = std::fs::read_to_string(work.path().join("diary"));
    assert_eq!(diary.expect("test: it is there"), "mine");
}

/// Everything is tried on a thread started afterwards, as the node's are.
#[test]
#[ignore = "run by the test above, in a process of its own"]
fn inside() {
    let Some(work) = std::env::var_os(INSIDE).map(PathBuf::from) else {
        return;
    };
    let places = Places {
        data: work.join("data"),
        sockets: vec![work.join("run")],
        read: vec![work.join("settings")],
    };
    assert_ne!(hold(&places).expect("test: confined"), Held::Not);
    std::thread::spawn(move || {
        what_it_keeps(&work);
        what_it_gave_up(&work);
        linux::no_more_sockets().expect("test: no more sockets");
        assert!(UnixStream::connect(work.join("other.sock")).is_err());
    })
    .join()
    .expect("test: what it may and may not");
    eprintln!("confined, and tried");
}

fn what_it_keeps(work: &Path) {
    let data = work.join("data");
    hypermesh_lib::private_dir(&data.join("keys")).expect("test: a folder of its own");
    hypermesh_lib::replace_file(&data.join("keys/key"), b"1").expect("test: write");
    hypermesh_lib::replace_file(&data.join("keys/key"), b"2").expect("test: replace");
    std::fs::rename(data.join("keys/key"), data.join("key")).expect("test: move");
    std::fs::remove_file(data.join("key")).expect("test: remove");
    std::fs::remove_dir_all(data.join("keys")).expect("test: remove a folder");
    std::fs::read(work.join("settings/config.toml")).expect("test: its settings");
    std::fs::read("/etc/hosts").expect("test: names");
    std::fs::read("/proc/meminfo").expect("test: the hardware");
    UnixListener::bind(work.join("run/ctl.sock")).expect("test: its socket");
    let udp = std::net::UdpSocket::bind("[::1]:0").expect("test: its network");
    let itself = udp.local_addr().expect("test: address");
    udp.send_to(b"x", itself).expect("test: send");
    UnixStream::pair().expect("test: what signals need");
}

fn what_it_gave_up(work: &Path) {
    let diary = work.join("diary");
    let mut gone = Vec::new();
    let mut refused = |what: &str, done: std::io::Result<()>| match done {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {}
        other => gone.push(format!("{what}: {other:?}")),
    };
    refused("read", std::fs::read(&diary).map(drop));
    refused("list", std::fs::read_dir(work).map(drop));
    refused("write", std::fs::write(work.join("new"), "x"));
    refused("change", append(&diary));
    refused("remove", std::fs::remove_file(&diary));
    let open = std::os::unix::fs::PermissionsExt::from_mode(0o777);
    refused("open to all", std::fs::set_permissions(&diary, open));
    refused("move in", std::fs::rename(&diary, work.join("data/diary")));
    refused("settings", append(&work.join("settings/config.toml")));
    let parent = format!("/proc/{}/environ", std::os::unix::process::parent_id());
    refused("another process", std::fs::read(parent).map(drop));
    refused("a program", Command::new("/bin/true").status().map(drop));
    refused("in its place", Err(Command::new("/bin/true").exec()));
    let port = std::env::var("CONFINED_TEST_PORT").expect("test: port");
    let port: u16 = port.parse().expect("test: port");
    let tcp = std::net::TcpStream::connect(("::1", port));
    refused("TCP", tcp.map(drop));
    refused("a pair", UnixDatagram::pair().map(drop));
    refused("a process", call(|| unsafe { libc::fork() }));
    let netfilter = || unsafe { libc::socket(libc::AF_NETLINK, libc::SOCK_RAW, 12) };
    refused("the firewall", call(netfilter));
    let raw = || unsafe { libc::socket(libc::AF_INET6, libc::SOCK_RAW, libc::IPPROTO_ICMPV6) };
    refused("raw packets", call(raw));
    assert!(gone.is_empty(), "it still can: {gone:#?}");
}

fn call(kernel: impl Fn() -> i32) -> std::io::Result<()> {
    match kernel() {
        -1 => Err(std::io::Error::last_os_error()),
        0 => std::process::exit(9), // the process that must not be
        _ => Ok(()),
    }
}

fn append(path: &Path) -> std::io::Result<()> {
    let mut file = std::fs::File::options().append(true).open(path)?;
    file.write_all(b"x")?;
    file.read_to_end(&mut Vec::new()).map(drop)
}
