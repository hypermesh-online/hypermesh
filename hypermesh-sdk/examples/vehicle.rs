// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Writes assets on one node, sends them into the matrix, and shows what another
//! node gets to see under each of the controls.
//!
//! ```text
//! cargo run -p hypermesh-sdk --example vehicle -- <socket of a> <socket of b> <address of b>
//! ```
//!
//! The nodes have to be connected to each other. `docs/guides/SDK.md` starts
//! two on one machine and goes through the output. The beta gate runs this.

use std::path::PathBuf;
use std::time::Duration;

use hypermesh_sdk::api::asset::{Controls, Stored};
use hypermesh_sdk::api::catalog::TypeDraft;
use hypermesh_sdk::{ConnectionMode, HyperMeshClient, SdkError};
use serde::{Deserialize, Serialize};

type Result<T, E = Box<dyn std::error::Error>> = std::result::Result<T, E>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Vehicle {
    vin: String,
    wheels: u8,
}

struct Node {
    client: HyperMeshClient,
    id: String,
}

impl Node {
    async fn at(socket: String) -> Result<Self> {
        let socket_path = Some(PathBuf::from(socket));
        let client = HyperMeshClient::connect(ConnectionMode::Local { socket_path }).await?;
        let id = client.node().status().await?.node_id;
        Ok(Self { client, id })
    }

    /// Whether this node learns of the asset within a few seconds.
    async fn learns_of(&self, asset: &Stored) -> Result<bool> {
        for _ in 0..20 {
            if !self.client.asset().find(&asset.asset_id).await?.is_empty() {
                return Ok(true);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Ok(false)
    }

    async fn read(&self, asset: &Stored) -> Result<Vehicle, SdkError> {
        let read = self.client.asset().read(&asset.asset_id).await?;
        Ok(read.payload)
    }
}

fn vehicle(vin: &str) -> Vehicle {
    Vehicle {
        vin: vin.into(),
        wheels: 4,
    }
}

/// Print what was found out, and stop if it is not as it should be.
fn show(what: &str, holds: bool) -> Result<()> {
    println!("  {} {what}", if holds { "ok " } else { "NOT" });
    holds.then_some(()).ok_or_else(|| what.into())
}

/// Node a says what a vehicle is.
async fn publish(a: &Node) -> Result<()> {
    println!("a publishes the type Vehicle");
    let schema = serde_json::json!({
        "type": "object",
        "required": ["vin", "wheels"],
        "properties": {
            "vin": { "type": "string", "minLength": 17, "maxLength": 17 },
            "wheels": { "type": "integer", "minimum": 2 }
        }
    });
    let draft = TypeDraft::new("Vehicle", "1.0.0", schema);
    let published = a.client.catalog().publish(&draft).await?;
    println!("  its schema's hash is {}", published.type_hash);

    let wrong = vehicle("too short");
    let refused = a
        .client
        .asset()
        .write("Vehicle", &wrong, Controls::default());
    let refused = refused.await.err().ok_or("a wrong value was written")?;
    show("a value that does not fit is refused", true)?;
    println!("      {refused}");
    Ok(())
}

/// A public asset: its shards go to peers, and whoever learns of it reads it.
async fn public(a: &Node, b: &Node) -> Result<()> {
    println!("a writes a public vehicle");
    let car = vehicle("WVWZZZ1JZXW000001");
    let stored = a
        .client
        .asset()
        .write("Vehicle", &car, Controls::public())
        .await?;
    for shard in &stored.placements {
        let sent = if shard.sent { "sent" } else { "not sent" };
        println!("  shard {} {sent} to {}", shard.shard, shard.coordinate);
    }
    let cell = b.client.topology().position().await?;
    let at_b = stored
        .placements
        .iter()
        .all(|s| s.sent && s.coordinate == cell);
    show("that is where b is", at_b && !stored.placements.is_empty())?;
    show("b learns of it", b.learns_of(&stored).await?)?;
    let read = b.client.asset().read::<Vehicle>(&stored.asset_id).await?;
    show("b reads it", read.payload == car)?;
    show(
        "b finds that it fits its type",
        read.fits_type == Some(true),
    )
}

/// A private asset: no peer learns that it exists until it is shared with that peer.
async fn private(a: &Node, b: &Node) -> Result<()> {
    println!("a writes a private vehicle");
    let car = vehicle("WVWZZZ1JZXW000002");
    let stored = a
        .client
        .asset()
        .write("Vehicle", &car, Controls::private())
        .await?;
    show("b does not learn of it", !b.learns_of(&stored).await?)?;
    show("b cannot read it", b.read(&stored).await.is_err())?;

    let hour = Some(Duration::from_secs(3600));
    let sent = a.client.share().send(&stored.asset_id, &b.id, hour).await?;
    show("a shares it with b for an hour", sent.delivered)?;
    let may_open = a.client.share().list(Some(&stored.asset_id)).await?;
    let only_b = may_open.len() == 1 && may_open[0].recipient == b.id;
    show("a sees that b may open it, and nobody else", only_b)?;
    b.client.share().accept(&sent.invite_id).await?;
    show("b accepts, and reads it", b.read(&stored).await? == car)?;
    let revoked = a.client.share().revoke(&stored.asset_id, &b.id).await?;
    show("a will not renew b's key", revoked)
}

/// An asset for this device: no peer hears of it.
async fn device(a: &Node, b: &Node) -> Result<()> {
    println!("a writes a vehicle for its own device");
    let controls = Controls::private().on_this_device();
    let car = vehicle("WVWZZZ1JZXW000003");
    let stored = a.client.asset().write("Vehicle", &car, controls).await?;
    show("none of its shards left", stored.placements.is_empty())?;
    show("a reads it", a.read(&stored).await? == car)?;
    show("b does not learn of it", !b.learns_of(&stored).await?)
}

/// Dropping a peer: it gets nothing until it is connected to again.
async fn dropped(a: &Node, b: &Node, address: &str) -> Result<()> {
    println!("a drops b and writes another public vehicle");
    let was_connected = a.client.network().disconnect(&b.id).await?;
    show("b was connected", was_connected)?;
    let car = vehicle("WVWZZZ1JZXW000004");
    let stored = a
        .client
        .asset()
        .write("Vehicle", &car, Controls::public())
        .await?;
    show("b does not learn of it", !b.learns_of(&stored).await?)?;
    let peer = a.client.network().connect(address, Some(&b.id)).await?;
    show("a connects to b again", peer == b.id)?;
    show("b learns of it now", b.learns_of(&stored).await?)
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [a, b, address] = args
        .try_into()
        .map_err(|_| "usage: vehicle <a> <b> <address of b>")?;
    let (a, b) = (Node::at(a).await?, Node::at(b).await?);
    publish(&a).await?;
    public(&a, &b).await?;
    private(&a, &b).await?;
    device(&a, &b).await?;
    dropped(&a, &b, &address).await
}
