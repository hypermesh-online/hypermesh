// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Opening this machine's node: its identity, its chain and its names.
//!
//! A running daemon has its node open. A command must not open it a second
//! time beside the daemon, but ask the daemon.

use std::fs::{File, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use tracing::{info, warn};

use blockmatrix::bootstrap::{self as paths, DnsResolver, NodeBootstrap};
use blockmatrix::dns::local_names::LocalNames;
use blockmatrix::ipc::{DaemonState, IpcClient, LocalParts};
use blockmatrix::matrix::coordinate::MatrixCoordinate;
use blockmatrix::persistence::PersistenceManager;

use crate::bootstrap;
use crate::cli::Cli;
use crate::commands::node_transport::open_shard_store;

/// A command that has the node open is soon done with it.
const LOCK_WAIT: Duration = Duration::from_secs(5);

/// A node with a long chain on a slow machine needs longer to start.
const START_WAIT: Duration = Duration::from_secs(60);

pub(crate) struct LocalNode {
    pub(crate) coord: MatrixCoordinate,
    /// The node's id, which is also the name of its folder in `data_dir`.
    pub(crate) id: String,
    pub(crate) data_dir: PathBuf,
    pub(crate) boot: NodeBootstrap,
    pub(crate) persistence: Arc<PersistenceManager>,
    _lock: FolderLock,
}

impl LocalNode {
    /// Open the node in the data folder; the first time, create it. `None` if a daemon has it
    /// open, which is then the one to ask.
    pub(crate) async fn unless_running(cli: &Cli) -> Result<Option<Self>> {
        let data_dir = data_dir(cli)?;
        while !daemon_answers(cli).await? {
            // Keys, lent keys, messages and private assets all live in here.
            if let Err(e) = hypermesh_lib::private_dir(&data_dir) {
                bail!(
                    "{} cannot be closed to other users: {e}",
                    data_dir.display()
                );
            }
            // A daemon may have started since it was asked.
            if let Some(lock) = FolderLock::take(&data_dir)? {
                return Self::open(cli, data_dir, lock).await.map(Some);
            }
        }
        Ok(None)
    }

    /// The same for a command. It makes no node: what is stored in one that nobody knows of and
    /// nobody starts is as good as lost.
    pub(crate) async fn for_command(cli: &Cli) -> Result<Option<Self>> {
        let folder = data_dir(cli)?;
        if !folder.exists() && !daemon_answers(cli).await? {
            let why = nobody_answers().await;
            bail!("there is no node in {}, and {why}", folder.display());
        }
        Self::unless_running(cli).await
    }

    async fn open(cli: &Cli, data_dir: PathBuf, lock: FolderLock) -> Result<Self> {
        // The identity comes first: the node's folder is named after it. Older
        // versions named both after the matrix cell; what they left is adopted.
        let given = MatrixCoordinate::new(cli.coord_x, cli.coord_y, cli.coord_z)?;
        let legacy_key = paths::node_id(&given);
        let identity_dir = paths::adopt_legacy_identity(&data_dir, &legacy_key)?;
        let identity = blockmatrix::identity::FalconIdentity::load_or_create(&identity_dir)?;
        if let Err(e) = trustchain::ca::asset::begin(&data_dir.join("trustchain"), &identity).await
        {
            warn!("This node cannot sign for its assets: {e:#}");
        }
        let device = identity.node_id;
        let id = paths::state_dir_key(&device);
        paths::adopt_legacy_state_dir(&data_dir, &legacy_key, &id)?;
        let coord = matrix_cell(given, &device);

        let state = data_dir.join(&id).join("blockchain").join("metadata.json");
        let hardware_auth = cli.require_hardware_auth;
        let (boot, persistence) = if state.exists() {
            bootstrap::resume_node(&data_dir, &id, &identity_dir, coord, hardware_auth).await?
        } else {
            let new = (&data_dir, &id, &identity_dir);
            bootstrap::fresh_boot(new.0, new.1, new.2, coord, &device, hardware_auth).await?
        };
        restore_names(&boot, &data_dir, &id).await;
        boot.verify_self_sufficient().await?;
        report(&boot).await;
        Ok(Self {
            coord,
            id,
            data_dir,
            boot,
            persistence,
            _lock: lock,
        })
    }

    /// What the request handlers work on, before a network is added to it.
    pub(crate) fn state(&self, cli: &Cli) -> Result<DaemonState> {
        Ok(DaemonState::local(LocalParts {
            blockchain: self.boot.blockchain().clone(),
            persistence: self.persistence.clone(),
            shard_store: open_shard_store(cli, &self.data_dir, &self.id)?,
            coordinate: self.coord,
            node_id: self.id.clone(),
            network_id: cli.network_id.clone(),
            data_dir: self.data_dir.clone(),
            dns_resolver: self.boot.dns().clone(),
        }))
    }
}

/// Whether a daemon answers. One that has the node open but does not answer yet is starting, and is
/// waited for.
pub(crate) async fn daemon_answers(cli: &Cli) -> Result<bool> {
    let (client, folder) = (IpcClient::new(), data_dir(cli)?);
    let (begin, mut told) = (Instant::now(), false);
    while !client.is_daemon_running().await {
        if !FolderLock::is_held(&folder) {
            return Ok(false);
        }
        let here = FolderLock::socket(&folder).as_deref() == Some(client.socket_path());
        if begin.elapsed() > if here { START_WAIT } else { LOCK_WAIT } {
            return Err(in_use(&folder));
        }
        if here && !told && begin.elapsed() > LOCK_WAIT {
            eprintln!(
                "The node in {} is starting; waiting for it",
                folder.display()
            );
            told = true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(true)
}

/// That no node answers, and what to do about it.
pub(crate) async fn nobody_answers() -> String {
    let client = IpcClient::new();
    let socket = client.socket_path().display();
    if client.is_closed_to_us().await {
        return format!(
            "the one at {socket} answers only its own user and root. Put `sudo` before the command"
        );
    }
    format!(
        "none answers at {socket}. Start one with `hypermesh connect public`, or set \
         HYPERMESH_SOCK to the socket of the one that runs"
    )
}

pub(crate) fn in_use(folder: &Path) -> anyhow::Error {
    let (client, held) = (IpcClient::new(), FolderLock::socket(folder));
    let elsewhere = held.filter(|socket| socket != client.socket_path());
    let advice = match elsewhere {
        Some(socket) => format!(
            "Its socket is {}: set HYPERMESH_SOCK to that",
            socket.display()
        ),
        None => "If it is only just starting, try again".to_string(),
    };
    anyhow!(
        "a node has {} open, but does not answer at {}. {advice}",
        folder.display(),
        client.socket_path().display()
    )
}

/// The folder given with `--data-dir` or in the config file.
pub(crate) fn data_dir(cli: &Cli) -> Result<PathBuf> {
    let Some(in_home) = cli.data_dir.strip_prefix('~') else {
        return Ok(PathBuf::from(&cli.data_dir));
    };
    let home = dirs::home_dir().context("could not determine home directory")?;
    Ok(home.join(in_home.trim_start_matches('/')))
}

/// The cell given on the command line, or else the one the identity stands for.
fn matrix_cell(given: MatrixCoordinate, device: &str) -> MatrixCoordinate {
    if (given.x, given.y, given.z) != (0, 0, 0) {
        info!("Matrix cell given: ({}, {}, {})", given.x, given.y, given.z);
        return given;
    }
    let cell = MatrixCoordinate::derive_cell(device);
    info!(
        "Matrix cell of device {}...: ({}, {}, {})",
        hypermesh_lib::shorten(device, 16),
        cell.x,
        cell.y,
        cell.z
    );
    cell
}

async fn restore_names(boot: &NodeBootstrap, data_dir: &Path, id: &str) {
    match LocalNames::new(boot.dns(), data_dir, id).restore().await {
        Ok(count) => info!("Restored {count} registered name(s)"),
        Err(e) => warn!("Registered names not restored: {e:#}"),
    }
    extract_dns_from_blockchain(boot.dns(), boot).await;
}

/// Make the names on the chain resolve.
async fn extract_dns_from_blockchain(dns: &DnsResolver, boot: &NodeBootstrap) {
    for block in &boot.blockchain().get_chain().await {
        for (name, addr) in blockmatrix::dns::extract_dns_entries_from_block(block) {
            dns.register(name, addr).await;
        }
    }
}

async fn report(boot: &NodeBootstrap) {
    info!("=== Node Bootstrap Complete ===");
    info!("Genesis Block: {}", boot.genesis_block().hash);
    info!(
        "Certificate: {} (self-signed)",
        boot.localhost_certificate().subject
    );
    for (name, addr) in boot.dns().all_records().await {
        info!("DNS: {name} -> {addr}");
    }
}

/// Held by whoever has the node open. Two at once would each write the chain as they know it, and
/// one's clearing up would take the other's half-written files. The system lets go of it when the
/// process ends, however it ends.
pub(crate) struct FolderLock(#[allow(dead_code)] File);

impl FolderLock {
    /// Whether somebody has the folder's node open. Nothing is written to find out.
    fn is_held(data_dir: &Path) -> bool {
        // Shared, so that two who ask at once do not take each other for a node.
        let asked = File::open(data_dir.join("lock")).map(|file| file.try_lock_shared());
        matches!(asked, Ok(Err(TryLockError::WouldBlock)))
    }

    /// Where the one who has the node open answers, or will once it has started.
    fn socket(data_dir: &Path) -> Option<PathBuf> {
        let path = std::fs::read_to_string(data_dir.join("lock")).ok()?;
        (!path.is_empty()).then(|| PathBuf::from(path))
    }

    /// `None` if somebody else has the node open.
    pub(crate) fn take(data_dir: &Path) -> Result<Option<Self>> {
        let path = data_dir.join("lock");
        let mut options = File::options();
        let file = options.create(true).truncate(false).write(true).open(&path);
        let mut file = file.with_context(|| format!("open {}", path.display()))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(e)) => {
                return Err(e).with_context(|| format!("lock {}", path.display()));
            }
        }
        let socket = IpcClient::new().socket_path().display().to_string();
        file.set_len(0)?;
        file.write_all(socket.as_bytes())?;
        Ok(Some(Self(file)))
    }
}

#[cfg(test)]
#[path = "tests/local_node.rs"]
mod tests;
