// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What gold goes for, and with it the value of an amount in grams of gold.
//!
//! Gold is an asset like any other here: its price is what nodes paid for it.

use caesar_sdk::Amount;
use hypermesh_lib::economic::GoldGrams;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;

use super::{middle, one_per_pair, Prices};
use crate::gold_oracle::{OracleError, OracleFeed};

/// The name gold is traded under.
pub const GOLD: &str = "gold";
/// The units gold is weighed in: grams, kilograms and troy ounces.
const GRAMS: [(&str, Decimal); 3] = [("g", dec!(1)), ("kg", dec!(1000)), ("oz", dec!(31.1034768))];

impl Prices {
    /// What a gram of gold goes for in `currency`. `None` if nobody traded any for it.
    pub fn gold_gram(&self, currency: &str, money: bool) -> Option<Decimal> {
        let traded = self
            .of(GOLD)
            .into_iter()
            .filter(|price| price.money == money);
        let per_gram = traded.filter_map(|price| {
            let (_, grams) = GRAMS
                .iter()
                .find(|(unit, _)| *unit == price.quantity.unit())?;
            let per_unit = price.per_unit(currency)?;
            Some((price, per_unit.checked_div(*grams)))
        });
        middle(&one_per_pair(per_gram))
    }

    /// What `amount` is worth in gold.
    pub fn in_gold(&self, amount: &Amount, money: bool) -> Option<GoldGrams> {
        let gram = self.gold_gram(amount.currency(), money)?;
        amount
            .value()
            .checked_div(gram)
            .map(GoldGrams::from_decimal)
    }
}

/// Recorded trades as the source of [`crate::gold_oracle::GoldOracle`]: paid in US dollars, in
/// money.
#[async_trait::async_trait]
impl OracleFeed for Prices {
    async fn fetch_gold_price_usd(&self) -> Result<Decimal, OracleError> {
        let gram = self.gold_gram("USD", true).ok_or(OracleError::NoTrades)?;
        gram.checked_mul(dec!(31.1034768))
            .ok_or(OracleError::NoTrades)
    }

    fn feed_name(&self) -> &str {
        "recorded trades"
    }
}
