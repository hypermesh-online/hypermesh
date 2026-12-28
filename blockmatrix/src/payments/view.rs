// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! An exchange as its owner sees it.

use caesar::exchange::{Exchange, State};
use caesar_sdk::{Amount, Movement, Quantity};
use chrono::{DateTime, Utc};
use serde::Serialize;

use super::Kept;

#[derive(Debug, Clone, Serialize)]
pub struct ExchangeView {
    pub id: String,
    /// Whether this node pays, or is paid.
    pub pays: bool,
    /// The other node.
    pub with: String,
    pub asset: String,
    pub quantity: Quantity,
    pub amount: Amount,
    /// `open`, `ended`, `paying`, `sent`, `done` or `cancelled`.
    pub state: &'static str,
    pub account: String,
    /// The payee's provider, and whether it moves money.
    pub provider: String,
    pub money: bool,
    pub publish: bool,
    pub note: String,
    pub at: DateTime<Utc>,
    pub until: DateTime<Utc>,
    /// What left the payer's account.
    pub sent: Option<Movement>,
    /// What came into the payee's.
    pub received: Option<Movement>,
    /// Whether the other node has heard all that this one says.
    pub told: bool,
    /// Why it does not go on.
    pub problem: Option<String>,
}

impl Kept {
    pub(super) fn view(&self, node: &str) -> ExchangeView {
        let exchange = &self.exchange;
        let request = &exchange.request;
        let pays = request.payer == node;
        let details = exchange.details.clone().unwrap_or_default();
        let moved = exchange.sent.as_ref().map(|sent| sent.moved.clone());
        let came = exchange.received.as_ref().map(|it| it.moved.clone());
        ExchangeView {
            id: exchange.id.clone(),
            pays,
            with: other_node(exchange, node).to_string(),
            asset: request.asset.clone(),
            quantity: request.quantity.clone(),
            amount: request.amount.clone(),
            state: state_name(exchange),
            account: details.account,
            provider: request.via.name.clone(),
            money: request.via.money,
            publish: request.publish,
            note: details.note,
            at: request.at,
            until: request.until,
            sent: moved,
            received: came,
            told: self.told >= exchange.said_by(node),
            problem: self.problem.clone().or_else(|| exchange.not_paid.clone()),
        }
    }
}

pub(super) fn other_node<'a>(exchange: &'a Exchange, node: &str) -> &'a str {
    let request = &exchange.request;
    if request.payer == node {
        &request.payee
    } else {
        &request.payer
    }
}

fn state_name(exchange: &Exchange) -> &'static str {
    match exchange.state {
        State::Open if exchange.request.until <= Utc::now() => "ended",
        State::Open => "open",
        State::Paying => "paying",
        State::Sent => "sent",
        State::Done => "done",
        State::Cancelled => "cancelled",
    }
}
