// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! What the desk does with statements and with what is on its chain. Two nodes that pay each
//! other over the network are `tests/e2e/payment_scenario.py`.

use super::*;
use crate::matrix::MatrixCoordinate;
use chrono::Duration as Span;

type Outcome = Result<()>;

struct Side {
    identity: Arc<FalconIdentity>,
    chain: Arc<NodeBlockchain>,
}

impl Side {
    async fn new() -> Result<Self> {
        let identity = Arc::new(FalconIdentity::generate());
        let chain = Arc::new(NodeBlockchain::new(MatrixCoordinate::new(1, 1, 1)?));
        Ok(Self { identity, chain })
    }

    /// Its desk, as after a start of the node.
    async fn desk(&self) -> Result<Arc<PaymentDesk>> {
        let (chain, identity) = (self.chain.clone(), self.identity.clone());
        let desk = PaymentDesk::open(PaymentConfig::default(), "test", chain, identity).await?;
        Ok(Arc::new(desk))
    }
}

fn wish(payer: &Side) -> Result<Wish> {
    Ok(Wish {
        payer: payer.identity.node_id.clone(),
        asset: "gold".into(),
        quantity: "10 g".parse()?,
        amount: "900 EUR".parse()?,
        publish: true,
        note: String::new(),
        valid_for: Duration::from_secs(3600),
    })
}

/// What `desk` has to say about the exchange, one statement after the other.
async fn said(desk: &PaymentDesk, id: &str) -> Result<Vec<Step>> {
    let mut exchanges = desk.exchanges.lock().await;
    let exchange = &exchanges.find(id)?.exchange;
    let count = exchange.said_by(desk.node());
    Ok((0..count)
        .filter_map(|n| exchange.statement_by(desk.node(), n))
        .collect())
}

/// Tell `to` all that `from` has to say.
async fn tell(from: &PaymentDesk, to: &PaymentDesk, id: &str) -> Outcome {
    for step in said(from, id).await? {
        to.hear(from.node(), step).await?;
    }
    Ok(())
}

#[tokio::test]
async fn an_exchange_survives_restarts_and_ends_as_a_published_price() -> Outcome {
    let (seller, buyer) = (Side::new().await?, Side::new().await?);
    let id = seller.desk().await?.ask(wish(&buyer)?).await?.id;
    tell(&*seller.desk().await?, &*buyer.desk().await?, &id).await?;
    let paid = buyer.desk().await?.pay(&id[..8]).await?;
    assert_eq!((paid.state, paid.pays, paid.told), ("sent", true, false));

    let desk = seller.desk().await?;
    tell(&*buyer.desk().await?, &desk, &id).await?;
    let sent = desk.exchange(&id).await?.sent.context("nothing sent")?;
    desk.has_it_come(&id, &sent).await?;
    let (markets, trades) = seller.desk().await?.prices_of("gold").await;
    assert_eq!((markets.len(), trades.len()), (1, 1));
    // The sandbox keeps 1 %, so 10 g cost 900 and brought 891.
    assert_eq!(markets[0].typical.to_string(), "89.55");
    assert!(!markets[0].money, "a sandbox moves no money");
    let listed = desk.ledger.new_prices(&mut HashMap::new()).await;
    assert_eq!(listed.len(), 1, "it is published once, whatever restarts");
    Ok(())
}

#[tokio::test]
async fn only_the_two_nodes_are_heard_and_each_for_itself() -> Outcome {
    let (seller, buyer, other) = (Side::new().await?, Side::new().await?, Side::new().await?);
    let (a, b) = (seller.desk().await?, buyer.desk().await?);
    let id = a.ask(wish(&buyer)?).await?.id;
    let asked = said(&a, &id).await?.remove(0);
    let stranger = &other.identity.node_id;
    assert!(
        b.hear(stranger, asked.clone()).await.is_err(),
        "not its own statement"
    );
    let elsewhere = other.desk().await?.hear(a.node(), asked.clone()).await;
    assert!(elsewhere.is_err(), "addressed to another node");
    b.hear(a.node(), asked.clone()).await?;
    b.hear(a.node(), asked).await?;
    assert_eq!(
        b.exchanges().await.len(),
        1,
        "told twice, it is one request"
    );

    let cancelled = Cancelled {
        request: id.clone(),
        at: Utc::now(),
    };
    let cancelled = Statement::sign(&cancelled, &*other.identity)?;
    let refused = b.hear(stranger, Step::Cancelled(cancelled)).await;
    assert!(refused.is_err(), "a third node cannot cancel");
    let own = b.hear(a.node(), Step::NotPaid("trust me".into())).await;
    assert!(
        own.is_err(),
        "nobody else says what a provider told this node"
    );
    assert_eq!(b.exchange(&id).await?.state, "open");
    Ok(())
}

#[tokio::test]
async fn nobody_pays_twice_or_after_a_cancellation() -> Outcome {
    let (seller, buyer) = (Side::new().await?, Side::new().await?);
    let (a, b) = (seller.desk().await?, buyer.desk().await?);
    let (first, second) = (
        a.ask(wish(&buyer)?).await?.id,
        a.ask(wish(&buyer)?).await?.id,
    );
    tell(&a, &b, &first).await?;
    tell(&a, &b, &second).await?;
    assert!(a.pay(&first).await.is_err(), "the payee cannot pay itself");
    b.pay(&first).await?;
    assert!(b.pay(&first).await.is_err(), "paid is paid");
    assert!(b.cancel(&first).await.is_err(), "and cannot be cancelled");
    a.cancel(&second).await?;
    assert!(tell(&a, &b, &second).await.is_ok());
    assert!(b.pay(&second).await.is_err(), "it was withdrawn");
    Ok(())
}

#[tokio::test]
async fn after_a_crash_the_provider_is_asked_before_anything_is_paid_again() -> Outcome {
    let (seller, buyer) = (Side::new().await?, Side::new().await?);
    let a = seller.desk().await?;
    for (minutes, state) in [(1, "paying"), (3, "open")] {
        let id = a.ask(wish(&buyer)?).await?.id;
        let b = buyer.desk().await?;
        tell(&a, &b, &id).await?;
        // What is on the chain when the node dies while its provider pays.
        let since = Utc::now() - Span::minutes(minutes);
        b.ledger.write(&id, &Step::Paying(since)).await?;
        let b = buyer.desk().await?;
        assert!(b.pay(&id).await.is_err(), "it may be paid already");
        // The sandbox never knows a payment, so this one was not made.
        let answer = b.was_it_paid(&id).await;
        assert_eq!(answer.is_ok(), state == "open", "too early to say no");
        assert_eq!(b.exchange(&id).await?.state, state);
    }
    Ok(())
}

/// Settings written before there were payments are good, and a slip in them is not passed over.
#[tokio::test]
async fn a_provider_that_cannot_be_is_refused() -> Outcome {
    assert!(toml::from_str::<PaymentConfig>("acount = \"x\"").is_err());
    let config: PaymentConfig = toml::from_str("provider = \"my-bank\"")?;
    let refused = Till::new(config).provider().await.err();
    let why = refused.context("a program without a path")?.to_string();
    assert!(why.contains("the whole path"), "{why}");
    let sandbox = Till::new(toml::from_str("")?).provider().await?;
    assert!(!sandbox.is_money());
    Ok(())
}

#[tokio::test]
async fn a_peer_makes_only_so_many_requests() -> Outcome {
    let mut exchanges = Exchanges::default();
    for _ in 0..REQUESTS_A_DAY {
        exchanges.count_request("peer")?;
    }
    assert!(exchanges.count_request("peer").is_err());
    exchanges.count_request("another")
}
