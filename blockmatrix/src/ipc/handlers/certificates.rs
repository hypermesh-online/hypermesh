// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! `trustchain.issue`, `.validate`, `.revoke` and `.log`: certificates for
//! assets, this node's own and those of its peers. `trustchain.public`: what
//! this node tells anybody who asks, which is what a gateway passes on.

use std::future::Future;
use std::net::{IpAddr, UdpSocket};
use std::sync::Arc;

use serde_json::{json, Value};
use trustchain::ca::asset::{CertificateFacts, Wanted};
use trustchain::ct::log::{Entry, Issued, LogLine};

use super::put::{internal, invalid};
use crate::blockchain::present::author;
use crate::certificates::enquiry::{self, Enquiry};
use crate::certificates::{Answer, CertificateDesk, Question};
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::RpcError;
use crate::ipc::state::DaemonState;

/// Register the methods.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    add(handler, state, "trustchain.issue", issue);
    add(handler, state, "trustchain.validate", validate);
    add(handler, state, "trustchain.revoke", revoke);
    add(handler, state, "trustchain.log", log);
    add(handler, state, "trustchain.public", public);
}

fn add<F, Fut>(handler: &mut RequestHandler, state: &Arc<DaemonState>, name: &str, method: F)
where
    F: Fn(Value, Arc<DaemonState>) -> Fut + Copy + Send + Sync + 'static,
    Fut: Future<Output = Result<Value, RpcError>> + Send + 'static,
{
    let state = state.clone();
    let method = Arc::new(move |params| {
        let answer = method(params, state.clone());
        Box::pin(answer) as std::pin::Pin<Box<dyn Future<Output = _> + Send>>
    });
    handler.register(name, method);
}

fn desk(state: &DaemonState) -> Result<&CertificateDesk, RpcError> {
    let desk = state.certificates.as_deref();
    desk.ok_or_else(|| internal("this node's certificate authority did not open: its log says why"))
}

fn enquiry<'a>(state: &'a DaemonState, owner: &'a str) -> Result<Enquiry<'a>, RpcError> {
    Ok(Enquiry {
        desk: desk(state)?,
        network: state.network.as_deref(),
        owner,
    })
}

fn text<'a>(params: &'a Value, name: &str) -> Result<&'a str, RpcError> {
    let given = params[name].as_str();
    given.ok_or_else(|| invalid(format!("missing or invalid '{name}' parameter")))
}

/// The strings in the list `name`; none if it is not given.
fn list<'a>(params: &'a Value, name: &str) -> Result<Vec<&'a str>, RpcError> {
    let Value::Array(given) = &params[name] else {
        let absent = params[name].is_null();
        return absent
            .then(Vec::new)
            .ok_or_else(|| invalid(format!("'{name}' must be a list")));
    };
    let strings: Option<Vec<_>> = given.iter().map(Value::as_str).collect();
    strings.ok_or_else(|| invalid(format!("'{name}' must hold strings only")))
}

/// Get a certificate for an asset from its owner.
///
/// Params:
///   - `asset_id` (string, required)
///   - `owner` (string): its owner's node ID, if this node does not know it
///   - `names` (list): names registered for the asset
///   - `addresses` (list): addresses of this node
async fn issue(params: Value, state: Arc<DaemonState>) -> Result<Value, RpcError> {
    let asset = text(&params, "asset_id")?;
    let owner = match params["owner"].as_str() {
        Some(owner) => owner.to_string(),
        None => owner_of(&state, asset).await?,
    };
    let addresses = list(&params, "addresses")?;
    let addresses: Result<Vec<_>, _> = addresses.into_iter().map(own_address).collect();
    let names = list(&params, "names")?.into_iter().map(String::from);
    let wanted = Wanted {
        asset: asset.to_string(),
        names: names.collect(),
        addresses: addresses?,
    };
    let held = enquiry(&state, &owner)?.obtain(&wanted).await;
    serde_json::to_value(held.map_err(failed)?).map_err(internal)
}

/// Who wrote the asset's first entry, or shared it with this node.
async fn owner_of(state: &DaemonState, asset: &str) -> Result<String, RpcError> {
    let mut hash = [0u8; 32];
    hex::decode_to_slice(asset, &mut hash).map_err(|_| invalid(format!("{asset} is no asset")))?;
    let lineage = state.blockchain.asset_lineage(&hash).await;
    if let Some(first) = lineage.entries.first() {
        return Ok(author(first).to_string());
    }
    let map = state.shard_files().load_map(asset).ok();
    map.and_then(|map| map.key_owner)
        .ok_or_else(|| invalid(format!("the owner of asset {asset} is not known: name it")))
}

fn own_address(given: &str) -> Result<IpAddr, RpcError> {
    let address: IpAddr = given
        .parse()
        .map_err(|_| invalid(format!("{given} is no address")))?;
    // Only an address of this machine can be bound.
    UdpSocket::bind((address, 0))
        .map_err(|_| invalid(format!("{given} is not an address of this node")))?;
    Ok(address)
}

/// Whether a certificate is good, by the word of the node that issued it.
///
/// Params: `certificate` (string, required): PEM
async fn validate(params: Value, state: Arc<DaemonState>) -> Result<Value, RpcError> {
    let pem = text(&params, "certificate")?;
    let (said, der) = enquiry::read(pem).map_err(|e| invalid(format!("{e:#}")))?;
    let issuer = said.issuer.clone();
    let verdict = enquiry(&state, &issuer)?.verdict(&der).await;
    Ok(match verdict {
        Ok(verdict) => json!({
            "valid": verdict.revoked.is_none(),
            "reason": verdict.revoked.as_ref().map(|r| format!("it was revoked: {}", r.reason)),
            "certificate": verdict.facts,
        }),
        // Without its issuer nobody can say whether it was revoked.
        Err(e) => json!({"valid": false, "reason": format!("{e:#}"), "certificate": said}),
    })
}

/// Revoke a certificate this node issued.
///
/// Params: `serial` (string, required), `reason` (string)
async fn revoke(params: Value, state: Arc<DaemonState>) -> Result<Value, RpcError> {
    let serial = text(&params, "serial")?;
    let reason = params["reason"].as_str().unwrap_or("revoked by the owner");
    let revoked = desk(&state)?.authority.revoke(serial, reason);
    revoked.map_err(failed)?;
    Ok(json!({"serial": serial, "revoked": true, "reason": reason}))
}

/// Read and check the certificate log of a node.
///
/// Params: `owner` (string): its node ID; this node's if it is not given
async fn log(params: Value, state: Arc<DaemonState>) -> Result<Value, RpcError> {
    let owner = params["owner"].as_str().unwrap_or(&state.node_id);
    let log = enquiry(&state, owner)?.log().await.map_err(failed)?;
    let entries: anyhow::Result<Vec<_>> = log.lines.iter().map(shown).collect();
    Ok(json!({
        "owner": owner,
        "size": log.head.as_ref().map_or(0, |head| head.size),
        "root": log.head.as_ref().map(|head| hex::encode(head.root)),
        "entries": entries.map_err(failed)?,
    }))
}

fn shown(line: &LogLine) -> anyhow::Result<Value> {
    Ok(match line {
        LogLine::Public(Entry::Issued(issued)) => json!({"issued": issued.facts()?}),
        LogLine::Public(Entry::Revoked(revoked)) => json!({"revoked": revoked}),
        LogLine::Hidden(hash) => json!({"hidden": hex::encode(hash)}),
    })
}

/// What anybody may know of this node's certificates and names.
///
/// Params, one of:
///   - `log` (number): the log from this entry on, one page
///   - `serial` (string): a certificate, and whether it still stands
///   - `name` (string): the public asset with this name
///   - none: this node, its root and the size of its log
async fn public(params: Value, state: Arc<DaemonState>) -> Result<Value, RpcError> {
    let desk = desk(&state)?;
    let ask = |question| async move { desk.answer(&question, "nobody", &[], None).await };
    let answer = if let Some(from) = params["log"].as_u64() {
        ask(Question::Log(from)).await
    } else if let Some(serial) = params["serial"].as_str() {
        let (serial, seen) = (serial.to_string(), 0);
        ask(Question::Find { serial, seen }).await
    } else if let Some(name) = params["name"].as_str() {
        ask(Question::Name(name.to_string())).await
    } else {
        let head = desk.authority.log_page(0).head;
        return Ok(json!({
            "node_id": state.node_id,
            "root": desk.authority.root_pem(),
            "log_size": head.map_or(0, |head| head.size),
        }));
    };
    Ok(match answer {
        Answer::Log(page) => {
            let entries: anyhow::Result<Vec<_>> = page.lines.iter().map(shown).collect();
            json!({
                "owner": state.node_id,
                "size": page.head.as_ref().map_or(0, |head| head.size),
                "root": page.head.as_ref().map(|head| hex::encode(head.root)),
                "signature": page.head.as_ref().map(|head| hex::encode(&head.signature)),
                "entries": entries.map_err(failed)?,
            })
        }
        Answer::Found(found, revoked) => {
            let facts = CertificateFacts::read(&found.certificate).map_err(failed)?;
            json!({"found": true, "certificate": facts, "revoked": revoked})
        }
        Answer::Named(Some(named)) => json!({
            "found": true,
            "name": params["name"],
            "address": named.address,
            "asset": named.asset,
            "owner": state.node_id,
        }),
        _ => json!({"found": false}),
    })
}

/// A certificate this node issued, and whether it still stands.
pub(super) fn describe(issued: &Issued) -> Value {
    json!({
        "certificate": issued.facts,
        "public": issued.public,
        "logged_at": issued.logged_at,
        "revoked": issued.revoked,
    })
}

fn failed(e: anyhow::Error) -> RpcError {
    internal(format!("{e:#}"))
}
