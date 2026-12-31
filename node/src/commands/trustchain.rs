// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! `hypermesh trustchain`: certificates and names, which the daemon answers for, and signed files,
//! which need none.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{ensure, Context, Result};
use blockmatrix::bootstrap::identity_dir;
use blockmatrix::identity::FalconIdentity;
use clap::Subcommand;
use hypermesh_lib::sign::{changes, Algorithm};
use serde_json::json;
use trustchain::ca::asset::{check_file, sign_file};

use super::ask::service_ipc_call;
use super::print_json;
use crate::cli::Cli;
use crate::local_node::{daemon_answers, data_dir, in_use, FolderLock};

#[derive(Subcommand, Debug)]
pub enum TrustchainAction {
    /// List the certificates this node issued, and those it holds
    Certs,
    /// Get a certificate for an asset from its owner
    Issue {
        /// The asset's id
        asset: String,
        /// Node ID of the owner, if this node does not know it
        #[clap(long)]
        from: Option<String>,
        /// A name registered for the asset (repeatable)
        #[clap(long = "name")]
        names: Vec<String>,
        /// An address of this node (repeatable)
        #[clap(long = "address")]
        addresses: Vec<String>,
    },
    /// Ask the issuer of a certificate whether it stands, and check the answer
    Validate {
        /// Path to the certificate, in PEM form
        file: PathBuf,
    },
    /// Revoke a certificate this node issued
    Revoke {
        /// The certificate's serial number
        serial: String,
        /// Why, for whoever asks
        #[clap(long)]
        reason: Option<String>,
    },
    /// Read and check a node's certificate log
    Log {
        /// Node ID (default: this node)
        node: Option<String>,
    },
    /// List the names registered on this node
    Zones,
    /// Sign a text file, such as a list of hashes, as the node in the data folder
    ///
    /// Writes `<file>.sig` for `openssl dgst -sha256 -verify`, and `<file>.proof` for `verify`.
    Sign { file: PathBuf },
    /// Check who signed a file, by the proof beside it
    Verify {
        file: PathBuf,
        /// Node ID of the one who should have signed it
        #[clap(long)]
        by: String,
    },
    /// Replace the key that the node in the data folder signs with. The node must not run
    ///
    /// It stays the same node: the old key names the new one. Peers that have met it with the new
    /// key refuse the old one.
    NewKey {
        #[clap(long, default_value = "falcon-1024", value_parser = algorithm)]
        algorithm: Algorithm,
    },
}

fn algorithm(name: &str) -> Result<Algorithm, String> {
    let names = || Algorithm::ALL.iter().map(|it| it.name());
    let known = Algorithm::ALL.iter().find(|it| it.name() == name);
    known
        .copied()
        .ok_or_else(|| format!("known are: {}", names().collect::<Vec<_>>().join(", ")))
}

pub(crate) async fn dispatch(action: TrustchainAction, cli: &Cli) -> Result<()> {
    let (method, params) = match action {
        TrustchainAction::Certs => ("trustchain.certs", json!({})),
        TrustchainAction::Issue {
            asset,
            from,
            names,
            addresses,
        } => (
            "trustchain.issue",
            json!({
                "asset_id": asset,
                "owner": from,
                "names": names,
                "addresses": addresses,
            }),
        ),
        TrustchainAction::Validate { file } => {
            let certificate = std::fs::read_to_string(&file)
                .with_context(|| format!("read {}", file.display()))?;
            ("trustchain.validate", json!({"certificate": certificate}))
        }
        TrustchainAction::Revoke { serial, reason } => (
            "trustchain.revoke",
            json!({"serial": serial, "reason": reason}),
        ),
        TrustchainAction::Log { node } => ("trustchain.log", json!({"owner": node})),
        TrustchainAction::Sign { file } => return sign(&file, cli).await,
        TrustchainAction::Verify { file, by } => return verify(&file, &by),
        TrustchainAction::NewKey { algorithm } => return new_key(algorithm, cli).await,
        TrustchainAction::Zones => ("dns.list", json!({})),
    };
    service_ipc_call(method, params, cli.json).await
}

/// Where the keys of the data folder's node are.
fn its_identity(data_dir: &Path) -> Result<PathBuf> {
    let identity = identity_dir(data_dir);
    ensure!(
        identity.exists(),
        "there is no node in {}; its first start makes one",
        data_dir.display()
    );
    Ok(identity)
}

async fn new_key(algorithm: Algorithm, cli: &Cli) -> Result<()> {
    let data_dir = data_dir(cli)?;
    let identity = its_identity(&data_dir)?;
    ensure!(
        !daemon_answers(cli).await?,
        "the node is running. Stop it first, with `hypermesh disconnect`"
    );
    let _lock = FolderLock::take(&data_dir)?.ok_or_else(|| in_use(&data_dir))?;
    let us = FalconIdentity::change_key(&identity, algorithm)?;
    eprintln!(
        "The node has a new key and stays the same node. Peers refuse the old key once they have \
         met the new one, so replace the copies you have of {}.",
        identity.display()
    );
    print_json(&json!({
        "node_id": us.node_id,
        "algorithm": algorithm.name(),
        "changes": changes(&us.public_key).len(),
    }))
}

/// With the data folder's node, whether it runs or not.
async fn sign(file: &Path, cli: &Cli) -> Result<()> {
    let data_dir = data_dir(cli)?;
    let identity = its_identity(&data_dir)?;
    let us = FalconIdentity::load_or_create(&identity)?;
    let signed = sign_file(&data_dir.join("trustchain"), &us, &read(file)?).await?;
    let (signature, proof) = (beside(file, "sig"), beside(file, "proof"));
    std::fs::write(&signature, &signed.signature)
        .with_context(|| format!("write {}", signature.display()))?;
    std::fs::write(&proof, &signed.proof).with_context(|| format!("write {}", proof.display()))?;
    print_json(&json!({"signed_by": us.node_id, "signature": signature, "proof": proof}))
}

fn verify(file: &Path, by: &str) -> Result<()> {
    let signer = check_file(&read(file)?, &read(&beside(file, "proof"))?, by)
        .with_context(|| format!("{} is not signed by {by}", file.display()))?;
    print_json(&json!({
        "signed_by": by,
        "signed_at": signer.signed.duration_since(UNIX_EPOCH)?.as_secs(),
        "root_key": signer.root_key,
    }))
}

fn read(file: &Path) -> Result<Vec<u8>> {
    std::fs::read(file).with_context(|| format!("read {}", file.display()))
}

fn beside(file: &Path, ending: &str) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".");
    name.push(ending);
    name.into()
}
