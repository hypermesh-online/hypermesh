// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Asks two connected nodes for everything else the SDK offers. `vehicle`
//! shows how to write assets. The beta gate runs this.
//!
//! ```text
//! cargo run -p hypermesh-sdk --example tour -- <socket of a> <socket of b>
//! ```

use std::collections::BTreeMap;
use std::future::Future;
use std::net::Ipv6Addr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hypermesh_sdk::api::asset::Controls;
use hypermesh_sdk::api::caesar::Request;
use hypermesh_sdk::api::package::Wanted;
use hypermesh_sdk::{ConnectionMode, HyperMeshClient};
use serde_json::json;

type Result<T, E = Box<dyn std::error::Error>> = std::result::Result<T, E>;

const MANIFEST: &str = r#"
[dashboard]
name = "tour"
version = "1.0.0"
domain = "tour.hypermesh"
description = "Shown by the SDK tour"

[access]
public = "index.html"
"#;

async fn node_at(socket: &str) -> Result<HyperMeshClient> {
    let socket_path = Some(PathBuf::from(socket));
    let client = HyperMeshClient::connect(ConnectionMode::Local { socket_path }).await?;
    Ok(client.with_timeout(Duration::from_secs(60)))
}

fn show(what: &str, holds: bool) -> Result<()> {
    println!("  {} {what}", if holds { "ok " } else { "NOT" });
    holds.then_some(()).ok_or_else(|| what.into())
}

/// Wait for something another node does, 10 seconds at most.
async fn until<F: Future<Output = bool>>(happened: impl Fn() -> F) {
    for _ in 0..50 {
        if happened().await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn matrix(a: &HyperMeshClient) -> Result<()> {
    let status = a.node().status().await?;
    println!("node {} runs {}", status.node_id, status.privacy_mode);
    let here = a.topology().position().await?;
    show(&format!("it is at {here}"), here == status.coordinate)?;
    let peers = a.network().peers().await?;
    show(
        "it has one peer",
        peers.peers.len() == 1 && status.peers == 1,
    )?;
    let there = peers.peers[0].coordinate;
    let near = a.topology().neighbors(1e18).await?;
    show(&format!("the peer is at {there}"), near == [there])?;
    let route = a.topology().route(here, there).await?;
    let path = a.topology().path(here, there).await?;
    let ends = (path.first(), path.last());
    println!(
        "  {} cells on the way, route quality {}",
        path.len(),
        route.route_quality
    );
    show("the path leads there", ends == (Some(&here), Some(&there)))
}

async fn chain(a: &HyperMeshClient) -> Result<()> {
    let height = a.blockchain().height().await?;
    println!("its chain has {} blocks", height + 1);
    let newest = a
        .blockchain()
        .block(height)
        .await?
        .ok_or("no newest block")?;
    let before = a
        .blockchain()
        .block(height - 1)
        .await?
        .ok_or("no block before it")?;
    show(
        "each names the one before",
        newest.previous_hash == before.hash,
    )?;
    let beyond = a.blockchain().block(height + 1).await?;
    show("there is none after the newest", beyond.is_none())?;
    show("the chain is valid", a.blockchain().validate().await?)
}

async fn files(a: &HyperMeshClient, folder: &Path) -> Result<()> {
    println!("it stores a file");
    let (path, copy) = (folder.join("tour.bin"), folder.join("copy.bin"));
    let content: Vec<u8> = (0..200_000u32).flat_map(u32::to_le_bytes).collect();
    std::fs::write(&path, &content)?;
    let stored = a.asset().store(&path, Controls::default()).await?;
    let again = a.asset().store(&path, Controls::default()).await?;
    show(
        "a second time adds nothing",
        again.already_stored && !stored.already_stored,
    )?;
    show(
        "it comes back whole",
        a.asset().fetch(&stored.asset_id).await? == content,
    )?;
    let size = a.asset().fetch_to(&stored.asset_id, &copy).await?;
    show(
        "into a file too",
        std::fs::read(&copy)? == content && size == content.len() as u64,
    )?;
    let known = a.asset().list().await?;
    show(
        "it is listed",
        known.iter().any(|asset| asset.asset_id == stored.asset_id),
    )?;
    let cpu = a.asset().find(&known[0].asset_id).await?;
    show("assets are found by their id", cpu.contains(&known[0]))
}

async fn types(a: &HyperMeshClient) -> Result<()> {
    println!("it knows the system types");
    let found = a.catalog().search("Cpu").await?;
    let cpu = found
        .iter()
        .find(|t| t.name == "Cpu")
        .ok_or("no Cpu type")?;
    let by_hash = a.catalog().get(&cpu.type_hash).await?;
    show(
        "Cpu is one, published by nobody",
        by_hash.publisher.is_none(),
    )
}

async fn messages(a: &HyperMeshClient, b: &HyperMeshClient) -> Result<()> {
    println!("it writes to its peer");
    let (from, to) = (
        a.node().status().await?.node_id,
        b.node().status().await?.node_id,
    );
    let id = a.message().send(&to, "hello").await?;
    let mut got = Vec::new();
    for _ in 0..20 {
        got = b.message().inbox(10).await?;
        if !got.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let arrived = got
        .iter()
        .find(|m| m.message_id == id)
        .ok_or("nothing arrived")?;
    show(
        "the peer can read it",
        arrived.body.as_deref() == Some("hello"),
    )?;
    let kept = a.message().history(&to, 10).await?;
    show(
        "it keeps a copy",
        kept.iter().any(|m| m.sender_node_id == from),
    )
}

async fn invites(a: &HyperMeshClient, b: &HyperMeshClient, folder: &Path) -> Result<()> {
    println!("it offers its peer an asset");
    let path = folder.join("offer.txt");
    std::fs::write(&path, "an offer")?;
    let stored = a.asset().store(&path, Controls::private()).await?;
    let to = b.node().status().await?.node_id;
    let sent = a.share().send(&stored.asset_id, &to, None).await?;
    let waiting = b.share().inbox().await?;
    show(
        "the invite waits",
        waiting.iter().any(|i| i.invite_id == sent.invite_id),
    )?;
    b.share().reject(&sent.invite_id).await?;
    show("the peer declines", b.share().inbox().await?.is_empty())
}

async fn names(a: &HyperMeshClient) -> Result<()> {
    println!("it keeps names, domains and dashboards");
    let name = a.dns().register("tour", Ipv6Addr::LOCALHOST).await?;
    show(
        "the name resolves",
        a.dns().resolve("tour").await?.as_ref() == Some(&name.address),
    )?;
    show(
        "an unknown one does not",
        a.dns().resolve("nobody").await?.is_none(),
    )?;
    show("names are listed", a.dns().list().await?.contains(&name))?;
    let domain = a.domain().register("tour.hypermesh").await?;
    show(
        "domains are listed",
        a.domain().list().await?.contains(&domain),
    )?;
    let page = BTreeMap::from([("index.html".to_string(), b"<h1>tour</h1>".to_vec())]);
    let deployed = a.dashboard().deploy("tour", MANIFEST, &page).await?;
    let dashboards = a.dashboard().list().await?;
    show(
        "dashboards are listed",
        dashboards.iter().any(|d| d.hash == deployed.hash),
    )
}

async fn certificates(a: &HyperMeshClient, b: &HyperMeshClient, folder: &Path) -> Result<()> {
    println!("it is the authority of its assets");
    let path = folder.join("site.txt");
    std::fs::write(&path, "a site")?;
    let site = a.asset().store(&path, Controls::public()).await?.asset_id;
    let name = "site.tour-of-a";
    a.dns()
        .register_for(&site, name, Ipv6Addr::LOCALHOST)
        .await?;
    let found = b.dns().find(name, None).await?.ok_or("no such name")?;
    show(
        "the peer finds its name",
        found.asset.as_ref() == Some(&site),
    )?;

    let peer = b.node().status().await?.node_id;
    let ask = || async {
        let names = [name];
        b.certificate()
            .issue(&site, Some(&found.owner), &names, &[])
            .await
    };
    show("it gets no certificate yet", ask().await.is_err())?;
    a.share().send(&site, &peer, None).await?;
    let held = ask().await?;
    show(
        "once it is shared, it does",
        b.certificate().held().await? == [held.clone()],
    )?;
    let pem = std::fs::read_to_string(&held.certificate_file)?;
    show(
        "the certificate stands",
        b.certificate().validate(&pem).await?.valid,
    )?;
    a.certificate()
        .revoke(&held.certificate.serial, "the tour is over")
        .await?;
    let verdict = b.certificate().validate(&pem).await?;
    show("until it is revoked", !verdict.valid)
}

async fn packages(a: &HyperMeshClient, b: &HyperMeshClient, folder: &Path) -> Result<()> {
    println!("it publishes a folder, and its peer installs it");
    let source = folder.join("package");
    std::fs::create_dir(&source)?;
    let manifest = "[package]\nname = \"tour\"\nversion = \"1.2.0\"\nlicense = \"MIT\"\n";
    std::fs::write(source.join("package.toml"), manifest)?;
    std::fs::write(source.join(".notes"), "for me")?;
    let published = a.package().publish(&source).await?;
    let left_out = published.left_out == [".notes"];
    show("but not its hidden files", left_out)?;

    let name = format!("tour@{}", published.package.publisher);
    until(|| async { b.package().versions(&name).await.is_ok() }).await;
    let versions = b.package().versions(&name).await?;
    show("the peer hears of it", versions == [published.package])?;
    let all = b.package().list().await?;
    show("and lists it", all == versions)?;
    let into = folder.join("installed");
    let wanted = Wanted {
        package: Some(&name),
        versions: Some("^1.0"),
        update: false,
    };
    let installed = b.package().install(wanted, &into).await?.packages;
    let there = std::fs::read_to_string(installed[0].folder.join("package.toml"))?;
    let as_asked = installed[0].package.wanted.as_deref() == Some("^1.0");
    show("then it has it", as_asked && there == manifest)
}

async fn payments(a: &HyperMeshClient, b: &HyperMeshClient) -> Result<()> {
    println!("it sells its peer something");
    let request = Request {
        from: &b.node().status().await?.node_id,
        asset: "tea",
        quantity: "2 kg",
        amount: "50 EUR",
        ..Request::default()
    };
    let asked = a.caesar().request(&request).await?;
    let is_there = || async { b.caesar().show(&asked.id).await.is_ok() };
    until(is_there).await;
    let paid = b.caesar().pay(&asked.id).await?;
    show("the peer pays", paid.pays && paid.sent.is_some())?;
    let is_done = || async {
        let sold = a.caesar().show(&asked.id).await;
        sold.is_ok_and(|sold| sold.state == "done")
    };
    until(is_done).await;
    let sold = a.caesar().list().await?;
    show("and the money came", sold[0].received.is_some())?;
    let prices = a.caesar().prices("tea").await?;
    let is_pretended = !prices.markets[0].money && prices.trades.len() == 1;
    show("in a sandbox, so it is not money", is_pretended)
}

async fn config(a: &HyperMeshClient) -> Result<()> {
    println!("it reads the user's configuration");
    let port = a.config().get("network.stoq_port").await?;
    show(
        "a value",
        a.config().show().await?["network"]["stoq_port"] == port,
    )?;
    let changed = a.raw_call(
        "config.set",
        json!({"key": "network.stoq_port", "value": 9393}),
    );
    show("and may not change it", changed.await.is_err())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [a, b] = args
        .try_into()
        .map_err(|_| "usage: tour <socket of a> <socket of b>")?;
    let (a, b) = (node_at(&a).await?, node_at(&b).await?);
    let folder = tempfile::tempdir()?;
    matrix(&a).await?;
    chain(&a).await?;
    files(&a, folder.path()).await?;
    types(&a).await?;
    messages(&a, &b).await?;
    invites(&a, &b, folder.path()).await?;
    names(&a).await?;
    certificates(&a, &b, folder.path()).await?;
    packages(&a, &b, folder.path()).await?;
    payments(&a, &b).await?;
    config(&a).await
}
