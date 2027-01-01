// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use rust_decimal_macros::dec;

/// A trade: who paid whom, for how much, how much was sent and received.
fn trade(nodes: (&str, &str), quantity: &str, moved: (&str, &str), minute: i64) -> Price {
    let at = DateTime::from_timestamp(minute * 60, 0).expect("test: a time");
    Price {
        exchange: format!("{nodes:?} {minute}"),
        network: "n".into(),
        asset: "gold".into(),
        quantity: quantity.parse().expect("test: a quantity"),
        sent: moved.0.parse().expect("test: an amount"),
        received: moved.1.parse().expect("test: an amount"),
        at,
        payer: nodes.0.into(),
        payee: nodes.1.into(),
        money: true,
        published: true,
    }
}

fn prices(trades: impl IntoIterator<Item = Price>) -> Prices {
    let mut prices = Prices::default();
    trades.into_iter().for_each(|trade| prices.add(trade));
    prices
}

#[test]
fn a_price_lies_between_what_it_cost_and_what_it_brought() {
    let trade = trade(("a", "b"), "10 g", ("910 EUR", "890 EUR"), 1);
    assert_eq!(trade.per_unit("EUR"), Some(dec!(90)));
    assert_eq!(trade.per_unit("USD"), None);
}

/// Each side may use its own currency.
#[test]
fn a_trade_across_currencies_is_a_price_in_both() {
    let known = prices([trade(("a", "b"), "10 g", ("1000 USD", "900 EUR"), 1)]);
    let markets = known.markets("gold");
    let figures: Vec<_> = markets
        .iter()
        .map(|m| (m.currency.as_str(), m.last))
        .collect();
    assert_eq!(figures, [("EUR", dec!(90)), ("USD", dec!(100))]);
}

/// Two nodes that trade with each other all day do not make the price.
#[test]
fn a_pair_of_nodes_counts_once() {
    let mut trades = vec![
        trade(("a", "b"), "1 g", ("90 EUR", "90 EUR"), 1),
        trade(("c", "d"), "1 g", ("92 EUR", "92 EUR"), 2),
    ];
    for minute in 10..40 {
        let nodes = if minute % 2 == 0 {
            ("x", "y")
        } else {
            ("y", "x")
        };
        trades.push(trade(nodes, "1 g", ("5000 EUR", "5000 EUR"), minute));
    }
    let market = &prices(trades).markets("gold")[0];
    assert_eq!((market.typical, market.trades), (dec!(92), 3));
    assert_eq!(
        (market.last, market.lowest, market.highest),
        (dec!(5000), dec!(90), dec!(5000))
    );
}

/// A later trade in another currency does not hide a pair's earlier one.
#[test]
fn a_pair_counts_in_each_currency() {
    let known = prices([
        trade(("a", "b"), "1 g", ("90 EUR", "90 EUR"), 1),
        trade(("a", "b"), "1 g", ("100 USD", "100 USD"), 2),
    ]);
    assert_eq!(known.markets("gold").len(), 2);
}

#[test]
fn what_went_through_a_sandbox_stays_apart() {
    let mut play = trade(("a", "b"), "1 g", ("1 EUR", "1 EUR"), 2);
    play.money = false;
    let known = prices([trade(("c", "d"), "1 g", ("90 EUR", "90 EUR"), 1), play]);
    let markets = known.markets("gold");
    let figures: Vec<_> = markets.iter().map(|m| (m.money, m.typical)).collect();
    assert_eq!(figures, [(false, dec!(1)), (true, dec!(90))]);
    assert_eq!(known.gold_gram("EUR", true), Some(dec!(90)));
}

#[test]
fn gold_is_weighed_in_more_than_one_unit() {
    let known = prices([
        trade(("a", "b"), "1 kg", ("90000 EUR", "90000 EUR"), 1),
        trade(
            ("c", "d"),
            "2 oz",
            ("5598.625824 EUR", "5598.625824 EUR"),
            2,
        ),
    ]);
    assert_eq!(known.gold_gram("EUR", true), Some(dec!(90)));
    let worth = "450 EUR".parse().expect("test: an amount");
    assert_eq!(
        known.in_gold(&worth, true).map(|grams| grams.0),
        Some(dec!(5))
    );
    assert_eq!(known.gold_gram("USD", true), None);
}

#[tokio::test]
async fn the_gold_oracle_reads_recorded_trades() {
    use crate::gold_oracle::{GoldOracle, OracleFeed};
    let known = prices([trade(("a", "b"), "1 oz", ("2400 USD", "2400 USD"), 1)]);
    let price = known.fetch_gold_price_usd().await.expect("test: a price");
    assert_eq!(price.round_dp(6), dec!(2400));
    let oracle = GoldOracle::new(dec!(2350));
    oracle.update_from_feed(&known).await.expect("test: update");
    assert!(prices([]).fetch_gold_price_usd().await.is_err());
}
