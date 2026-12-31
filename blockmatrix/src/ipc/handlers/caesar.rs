// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! `caesar.*`: ask another node for money, pay one, and see what things went for.
//!
//! What is asked for, paid and received is [`crate::payments`]' matter. Nothing is paid but by
//! `caesar.pay`.

use hypermesh_lib::Why;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::put::{internal, invalid};
use crate::ipc::handler::RequestHandler;
use crate::ipc::protocol::RpcError;
use crate::ipc::state::DaemonState;
use crate::payments::{PaymentDesk, Wish};

/// How long a request can be paid, unless it says otherwise.
const VALID_MINUTES: u64 = 24 * 60;

macro_rules! register {
    ($handler:ident, $state:ident, $($method:literal => $function:ident),+ $(,)?) => {
        $(
            let s = $state.clone();
            $handler.register(
                $method,
                Arc::new(move |params| {
                    let s = s.clone();
                    Box::pin(async move { $function(params, &s).await })
                }),
            );
        )+
    };
}

/// Register the `caesar.*` IPC methods.
pub fn register(handler: &mut RequestHandler, state: &Arc<DaemonState>) {
    register!(handler, state,
        "caesar.overview" => overview,
        "caesar.request" => request,
        "caesar.pay" => pay,
        "caesar.cancel" => cancel,
        "caesar.list" => list,
        "caesar.show" => show,
        "caesar.prices" => prices,
    );
}

/// Through whom this node pays, and what it knows prices of. Params: none.
async fn overview(_params: Value, state: &DaemonState) -> Result<Value, RpcError> {
    let desk = desk(state)?;
    let provider = match desk.provider().await {
        Ok(provider) => json!({ "name": provider.name, "money": provider.money }),
        Err(e) => json!({ "error": format!("{e:#}") }),
    };
    let exchanges = desk.exchanges().await;
    let waits = |pays| {
        let waiting = |state| matches!(state, "open" | "paying" | "sent");
        let theirs = exchanges.iter().filter(|e| e.pays == pays);
        theirs.filter(|e| waiting(e.state)).count()
    };
    Ok(json!({
        "node_id": state.node_id,
        "provider": provider,
        "to_pay": waits(true),
        "to_receive": waits(false),
        "priced_assets": desk.priced_assets().await,
    }))
}

/// Params:
///   - `from` (string, required): the node that is to pay
///   - `asset` (string, required): what it gets, by the name its prices are kept under
///   - `quantity` (string, required): how much of it, like `10 g`
///   - `amount` (string, required): what is asked for, like `900 EUR`
///   - `publish` (bool): let everybody see the price once it is paid
///   - `note` (string)
///   - `valid_minutes` (number): how long it can be paid; a day unless given
async fn request(params: Value, state: &DaemonState) -> Result<Value, RpcError> {
    let wish = Wish {
        payer: text(&params, "from")?.to_string(),
        asset: text(&params, "asset")?.to_string(),
        quantity: text(&params, "quantity")?.parse().map_err(refused)?,
        amount: text(&params, "amount")?.parse().map_err(refused)?,
        publish: params["publish"].as_bool().unwrap_or_default(),
        note: params["note"].as_str().unwrap_or_default().to_string(),
        valid_for: valid_for(&params["valid_minutes"])?,
    };
    let asked = desk(state)?.ask(wish).await.map_err(refused)?;
    serde_json::to_value(asked).map_err(internal)
}

/// Pay a request. Params: `id` (string, required).
async fn pay(params: Value, state: &DaemonState) -> Result<Value, RpcError> {
    let paid = desk(state)?.pay(text(&params, "id")?).await;
    serde_json::to_value(paid.map_err(refused)?).map_err(internal)
}

/// Withdraw a request of this node, or decline one of another. Params: `id` (string, required).
async fn cancel(params: Value, state: &DaemonState) -> Result<Value, RpcError> {
    let cancelled = desk(state)?.cancel(text(&params, "id")?).await;
    serde_json::to_value(cancelled.map_err(refused)?).map_err(internal)
}

/// The exchanges of this node, the newest first. Params: none.
async fn list(_params: Value, state: &DaemonState) -> Result<Value, RpcError> {
    let exchanges = desk(state)?.exchanges().await;
    Ok(json!({ "count": exchanges.len(), "exchanges": exchanges }))
}

/// One exchange, with what it was worth in gold. Params: `id` (string, required).
async fn show(params: Value, state: &DaemonState) -> Result<Value, RpcError> {
    let desk = desk(state)?;
    let exchange = desk.exchange(text(&params, "id")?).await.map_err(refused)?;
    let in_gold = desk.in_gold(&exchange.amount, exchange.money).await;
    let mut reply = serde_json::to_value(exchange).map_err(internal)?;
    reply["amount_in_grams_of_gold"] = in_gold.into();
    Ok(reply)
}

/// What an asset goes for, and the trades that say so, the newest first. Params:
///   - `asset` (string, required)
///   - `limit` (number): how many trades; 20 unless given
async fn prices(params: Value, state: &DaemonState) -> Result<Value, RpcError> {
    let asset = text(&params, "asset")?;
    let (markets, mut trades) = desk(state)?.prices_of(asset).await;
    let limit = params["limit"].as_u64().unwrap_or(20);
    let known = trades.len();
    trades.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    Ok(json!({ "asset": asset, "markets": markets, "known": known, "trades": trades }))
}

fn desk(state: &DaemonState) -> Result<&Arc<PaymentDesk>, RpcError> {
    let desk = state.payments.as_ref();
    desk.ok_or_else(|| internal("this node takes no payments: see its log"))
}

fn text<'a>(params: &'a Value, name: &str) -> Result<&'a str, RpcError> {
    let given = params[name].as_str().map(str::trim);
    let given = given.filter(|text| !text.is_empty());
    given.ok_or_else(|| invalid(format!("'{name}' is missing")))
}

fn valid_for(minutes: &Value) -> Result<Duration, RpcError> {
    let minutes = match minutes {
        Value::Null => Some(VALID_MINUTES),
        given => given.as_u64(),
    };
    let seconds = minutes.and_then(|minutes| minutes.checked_mul(60));
    seconds
        .map(Duration::from_secs)
        .ok_or_else(|| invalid("'valid_minutes' is not a number of minutes"))
}

/// Nothing is wrong with the node: what was asked of it cannot be done.
fn refused(error: impl Into<anyhow::Error>) -> RpcError {
    let error = error.into();
    let why = Why::of(&error).unwrap_or(Why::Invalid);
    why.says(format!("{error:#}")).into()
}
