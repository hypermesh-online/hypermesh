// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! `package`: folders of files that nodes publish and install from each other.

use std::path::PathBuf;

use anyhow::Result;
use clap::Subcommand;
use hypermesh_sdk::api::package::Wanted;
use hypermesh_sdk::SdkError;
use serde::Serialize;
use serde_json::json;

use super::ask::{answer, need_daemon, running_node, service_ipc_call};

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
    match action {
        PackageAction::Publish {
            folder,
            allow_secrets,
        } => {
            need_daemon("package.publish", json).await;
            let node = running_node().await?;
            let published = match allow_secrets {
                true => node.package().publish_with_secrets(&folder).await,
                false => node.package().publish(&folder).await,
            };
            say("package.publish", published, json)
        }
        PackageAction::Install {
            package,
            version,
            into,
            update,
        } => {
            need_daemon("package.install", json).await;
            let wanted = Wanted {
                package: package.as_deref(),
                versions: version.as_deref(),
                update,
            };
            let node = running_node().await?;
            let installed = node.package().install(wanted, &into).await;
            say("package.install", installed, json)
        }
        PackageAction::Info { package } => {
            service_ipc_call("package.info", json!({ "package": package }), json).await
        }
        PackageAction::List => service_ipc_call("package.list", json!({}), json).await,
    }
}

fn say(method: &str, done: Result<impl Serialize, SdkError>, json: bool) -> Result<()> {
    let done = match done {
        Ok(done) => Ok(serde_json::to_value(done)?),
        Err(e) => Err(e.into()),
    };
    answer(method, done, json)
}
