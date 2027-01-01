// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What a running node may do on its machine. Before it meets a stranger it gives up every right it
//! does not need: whoever breaks into it finds the node's own folder, and not its user's files.
//!
//! - It writes nowhere but in its data folder. Elsewhere it reads what the system tells everybody.
//! - It starts no program (but for one that pays, through a helper: [`begin_teller`]), makes no TCP connection, and looks into no other process.
//! - Once its socket is open it can reach nobody else's on this machine: the desktop's would start
//!   programs for it.
//!
//! Linux holds it to that, with Landlock and seccomp, and needs no special rights for it. What it
//! has given up it cannot get back.

use std::io::ErrorKind::ConnectionRefused;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use anyhow::Result;
use tracing::{info, warn};

use blockmatrix::ipc::protocol::socket_path;
use blockmatrix::ipc::HypermeshConfig;

use crate::cli::Cli;
use crate::local_node::data_dir;

#[cfg(target_os = "linux")]
mod linux;

/// Where the guide says how to give the node a user of its own.
const AS_A_SERVICE: &str = "docs/guides/INSTALL.md#as-a-service";

/// How much of it the system does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
enum Held {
    Fully,
    /// By an older kernel, which knows some of it.
    Partly,
    Not,
}

/// The folders and files a node works with.
struct Places {
    data: PathBuf,
    /// Of its sockets.
    sockets: Vec<PathBuf>,
    /// Its settings, and the certificate of the gateway it asks.
    read: Vec<PathBuf>,
}

impl Places {
    fn of(cli: &Cli) -> Result<Self> {
        let data = data_dir(cli)?;
        hypermesh_lib::private_dir(&data)?;
        let mut sockets = Vec::new();
        for socket in [Some(socket_path()), cli.public_socket.clone()] {
            let folder = socket.as_deref().and_then(Path::parent);
            sockets.extend(folder.map(Path::to_path_buf));
        }
        for folder in &sockets {
            std::fs::create_dir_all(folder)?;
        }
        let settings = HypermeshConfig::default_path();
        let settings = settings.parent().map(Path::to_path_buf);
        let given = [settings, cli.config.clone(), cli.gateway_cert.clone()];
        Ok(Self {
            data,
            sockets,
            read: given.into_iter().flatten().collect(),
        })
    }
}

/// Give up what a node never needs. Call it before the program has a second thread: only what a
/// thread starts afterwards is held to it as well. Returns the line to what runs the owner's
/// payment program from now on, if there is one.
pub(crate) fn before_the_network(cli: &Cli) -> Result<Option<UnixStream>> {
    if cli.kernel_filter {
        warn!("With the kernel filter this node keeps all its rights on this machine");
        return Ok(None);
    }
    let places = Places::of(cli)?;
    let program = crate::config::load_config(cli)?.payments.program();
    let teller = program.map(|program| begin_teller(&program)).transpose()?;
    clear_dead_sockets(cli);
    let held = hold(&places).unwrap_or_else(|e| {
        warn!("{e:#}");
        Held::Not
    });
    let folder = places.data.display();
    match held {
        Held::Fully => info!("This node is confined to {folder}"),
        Held::Partly => info!("This node is confined to {folder}, as far as this kernel can"),
        Held::Not => warn!(
            "This system cannot confine the node to its folder: whoever breaks into it can do what \
             you can. Give it a user of its own: {AS_A_SERVICE}"
        ),
    }
    Ok(teller)
}

/// A second process of this program, with all its user's rights and one task.
fn begin_teller(program: &Path) -> Result<UnixStream> {
    let (here, there) = UnixStream::pair()?;
    let itself = std::env::current_exe()?;
    std::process::Command::new(itself)
        .arg("teller")
        .arg(program)
        .stdin(std::os::fd::OwnedFd::from(there))
        .stdout(std::process::Stdio::null())
        .spawn()?;
    Ok(here)
}

/// Be that process. Its standard input is the line to the node.
pub(crate) async fn be_teller(program: PathBuf) -> Result<()> {
    use std::os::fd::AsFd;
    let line = std::io::stdin().as_fd().try_clone_to_owned()?;
    Ok(caesar_sdk::program::teller::serve(line.into(), program).await?)
}

/// Its own socket is open: it needs no other on this machine.
pub(crate) fn once_it_listens(cli: &Cli) {
    if cli.kernel_filter {
        return;
    }
    #[cfg(target_os = "linux")]
    if let Err(e) = linux::no_more_sockets() {
        warn!("This node can still reach other programs' sockets: {e:#}");
    }
}

/// One that was killed left them behind, and later this node may not be allowed to remove them.
fn clear_dead_sockets(cli: &Cli) {
    for path in [Some(socket_path()), cli.public_socket.clone()] {
        let Some(path) = path else { continue };
        let refused = UnixStream::connect(&path).is_err_and(|e| e.kind() == ConnectionRefused);
        if refused {
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[cfg(target_os = "linux")]
fn hold(places: &Places) -> Result<Held> {
    linux::hold(places)
}

#[cfg(not(target_os = "linux"))]
fn hold(_places: &Places) -> Result<Held> {
    Ok(Held::Not)
}

#[cfg(all(test, target_os = "linux"))]
#[path = "tests/confine.rs"]
mod tests;
