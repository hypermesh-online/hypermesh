// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! `package`: folders of files that nodes publish and install from each other.

use std::path::{absolute, PathBuf};

use anyhow::Result;
use clap::Subcommand;
use serde_json::json;

use super::connect::service_ipc_call;

#[derive(Subcommand, Debug)]
pub enum PackageAction {
    /// Publish a folder with a package.toml under this node's name
    Publish {
        folder: PathBuf,
        /// Publish though a file seems to hold a key or password
        #[clap(long)]
        allow_secrets: bool,
    },
    /// Install a package and what it needs, or all that a folder's package.lock names
    Install {
        /// Its name and publisher, name@<node id>; the name alone for one of this node
        package: Option<String>,
        /// Which versions will do, like "^1.2" [default: the newest]
        #[clap(long, value_name = "RANGE", requires = "package")]
        version: Option<String>,
        /// Folder to install into
        #[clap(long, value_name = "FOLDER", default_value = "packages")]
        into: PathBuf,
        /// Take the newest versions that fit, not those in package.lock
        #[clap(long)]
        update: bool,
    },
    /// Show every version of a package
    Info {
        /// Its name, or name@<node id>
        package: String,
    },
    /// List the packages this node knows
    List,
}

pub(crate) async fn dispatch(action: PackageAction, json: bool) -> Result<()> {
    // The daemon has its own working directory.
    let (method, params) = match action {
        PackageAction::Publish {
            folder,
            allow_secrets,
        } => {
            let folder = absolute(folder)?;
            let params = json!({ "folder": folder, "allow_secrets": allow_secrets });
            ("package.publish", params)
        }
        PackageAction::Install {
            package,
            version,
            into,
            update,
        } => {
            let into = absolute(into)?;
            let params =
                json!({ "package": package, "version": version, "into": into, "update": update });
            ("package.install", params)
        }
        PackageAction::Info { package } => ("package.info", json!({ "package": package })),
        PackageAction::List => ("package.list", json!({})),
    };
    service_ipc_call(method, params, json).await
}
