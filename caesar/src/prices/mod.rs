// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Prices, as the nodes that paid and were paid them say.
//!
//! A price point proves that two nodes said it, not that they traded: two nodes of one owner can
//! say anything. A typical price is therefore a middle one, in which every pair of nodes counts
//! once. What went through a sandbox is never mixed with what was paid in money.

pub mod gold;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result};
use caesar_sdk::{Amount, Quantity};
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::exchange::{Exchange, SignatureCheck, Statement, Step};

/// How many trades, from the newest, a typical price is taken from.
const TRADES: usize = 25;
const DECIMALS: u32 = 12;

/// The three statements of an exchange. Anybody can check them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PricePoint {
    pub asked: Statement,
    pub sent: Statement,
    pub received: Statement,
}

/// What a price point says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Price {
    pub exchange: String,
    /// The network it was made in.
    pub network: String,
    pub asset: String,
    pub quantity: Quantity,
    /// What it cost the payer.
    pub sent: Amount,
    /// What it brought the payee.
    pub received: Amount,
    pub at: DateTime<Utc>,
    pub payer: String,
    pub payee: String,
    /// `false`: it went through a sandbox, and no money moved.
    pub money: bool,
    /// Whether both sides agreed that everybody may see it.
    pub published: bool,
}

/// What one unit of something goes for in one currency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Market {
    pub unit: String,
    pub currency: String,
    pub money: bool,
    /// The middle one of the latest trades, one for each pair of nodes.
    pub typical: Decimal,
    pub last: Decimal,
    pub lowest: Decimal,
    pub highest: Decimal,
    /// How many trades these figures are from.
    pub trades: usize,
}

impl PricePoint {
    /// What it says, if the two nodes it names signed it.
    pub fn read(&self, check: SignatureCheck) -> Result<Price> {
        let mut exchange = Exchange::begin_public(self.asked.clone(), check)?;
        exchange.apply(&Step::Sent(self.sent.clone()), check)?;
        exchange.apply(&Step::Received(self.received.clone()), check)?;
        let sent = exchange.sent.context("nothing was sent")?;
        let received = exchange.received.context("nothing was received")?;
        let request = exchange.request;
        Ok(Price {
            exchange: exchange.id,
            network: request.network,
            asset: request.asset,
            quantity: request.quantity,
            sent: sent.moved.amount,
            received: received.moved.amount,
            at: received.moved.at,
            payer: request.payer,
            payee: request.payee,
            money: request.via.money,
            published: request.publish,
        })
    }
}

impl Price {
    /// What one unit went for in `currency`: the middle between what it cost and what it brought,
    /// if both were in it.
    pub fn per_unit(&self, currency: &str) -> Option<Decimal> {
        let sides = [&self.sent, &self.received];
        let of_unit = |side: &&Amount| side.value().checked_div(self.quantity.value());
        let sides: Vec<Decimal> = sides
            .iter()
            .filter(|side| side.currency() == currency)
            .map(of_unit)
            .collect::<Option<_>>()?;
        middle(&sides)
    }

    fn currencies(&self) -> BTreeSet<&str> {
        [self.sent.currency(), self.received.currency()].into()
    }
}

/// The prices a node knows: its own, and those that others published.
#[derive(Debug, Default)]
pub struct Prices {
    known: BTreeMap<String, Price>,
}

impl Prices {
    /// Take in a price. Both nodes of an exchange may have published it; it counts once.
    pub fn add(&mut self, price: Price) {
        self.known.entry(price.exchange.clone()).or_insert(price);
    }

    /// The prices of `asset`, the newest first.
    pub fn of(&self, asset: &str) -> Vec<&Price> {
        let mut prices: Vec<_> = self.known.values().filter(|p| p.asset == asset).collect();
        prices.sort_by(|a, b| (b.at, &b.exchange).cmp(&(a.at, &a.exchange)));
        prices
    }

    /// Everything that has a price.
    pub fn assets(&self) -> BTreeSet<&str> {
        self.known
            .values()
            .map(|price| price.asset.as_str())
            .collect()
    }

    /// What `asset` goes for, in each unit and currency it was traded in.
    pub fn markets(&self, asset: &str) -> Vec<Market> {
        let prices = self.of(asset);
        let mut kinds = BTreeSet::new();
        for price in &prices {
            for currency in price.currencies() {
                kinds.insert((price.quantity.unit(), currency, price.money));
            }
        }
        let of_kind = |(unit, currency, money): (&str, &str, bool)| {
            let traded = prices
                .iter()
                .filter(|price| price.quantity.unit() == unit && price.money == money);
            let latest = one_per_pair(traded.map(|price| (*price, price.per_unit(currency))));
            Some(Market {
                unit: unit.to_string(),
                currency: currency.to_string(),
                money,
                typical: middle(&latest)?,
                last: *latest.first()?,
                lowest: *latest.iter().min()?,
                highest: *latest.iter().max()?,
                trades: latest.len(),
            })
        };
        kinds.into_iter().filter_map(of_kind).collect()
    }
}

/// The latest figure of each pair of nodes, from the newest on. Who paid whom does not matter.
fn one_per_pair<'a>(prices: impl Iterator<Item = (&'a Price, Option<Decimal>)>) -> Vec<Decimal> {
    let mut pairs = BTreeSet::new();
    let latest = prices.filter_map(|(price, figure)| {
        let figure = figure?;
        let (payer, payee) = (&price.payer, &price.payee);
        let is_new = pairs.insert((payer.min(payee), payer.max(payee)));
        is_new.then(|| figure.round_dp(DECIMALS))
    });
    latest.take(TRADES).collect()
}

/// The middle one, or between the two middle ones.
fn middle(figures: &[Decimal]) -> Option<Decimal> {
    let mut sorted = figures.to_vec();
    sorted.sort();
    let (low, high) = ((sorted.len().checked_sub(1)?) / 2, sorted.len() / 2);
    let both = sorted[low].checked_add(sorted[high])?;
    Some((both / Decimal::TWO).normalize())
}

#[cfg(test)]
#[path = "tests/prices.rs"]
mod tests;
