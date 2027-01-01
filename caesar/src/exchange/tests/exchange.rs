// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use hypermesh_lib::NodeSigner;
use trustchain::FalconIdentity;

const CHECK: SignatureCheck = FalconIdentity::verify_signature;

struct Two {
    payee: FalconIdentity,
    payer: FalconIdentity,
}

fn details() -> Details {
    Details {
        account: "acc".into(),
        note: String::new(),
        salt: "1".into(),
    }
}

impl Two {
    fn new() -> Self {
        Self {
            payee: FalconIdentity::generate(),
            payer: FalconIdentity::generate(),
        }
    }

    fn request(&self) -> Request {
        let at = Utc::now();
        Request {
            network: "n".into(),
            payee: self.payee.node_id.clone(),
            payer: self.payer.node_id.clone(),
            asset: "gold".into(),
            quantity: "10 g".parse().expect("test: a quantity"),
            amount: "900 EUR".parse().expect("test: an amount"),
            details: details().hash(),
            via: bank(),
            publish: false,
            at,
            until: at + Duration::hours(1),
        }
    }

    fn asked(&self, request: &Request) -> Asked {
        Asked {
            request: Statement::sign(request, &self.payee).expect("test: sign"),
            details: details(),
        }
    }

    fn begin(&self) -> Exchange {
        Exchange::begin(self.asked(&self.request()), CHECK).expect("test: begin")
    }

    fn sent(&self, exchange: &Exchange, by: &FalconIdentity) -> Step {
        let sent = Sent {
            request: exchange.id.clone(),
            moved: moved("901 EUR"),
            via: bank(),
        };
        Step::Sent(Statement::sign(&sent, by).expect("test: sign"))
    }

    fn received(&self, exchange: &Exchange, sent: &Step) -> Step {
        let Step::Sent(sent) = sent else {
            panic!("test: not a payment")
        };
        let received = Received {
            request: exchange.id.clone(),
            sent: sent.id(),
            moved: moved("890 EUR"),
            via: bank(),
        };
        Step::Received(Statement::sign(&received, &self.payee).expect("test: sign"))
    }

    fn cancelled(&self, exchange: &Exchange, by: &FalconIdentity) -> Step {
        let cancelled = Cancelled {
            request: exchange.id.clone(),
            at: Utc::now(),
        };
        Step::Cancelled(Statement::sign(&cancelled, by).expect("test: sign"))
    }
}

fn bank() -> Provider {
    Provider {
        name: "bank".into(),
        money: true,
    }
}

fn moved(amount: &str) -> Movement {
    Movement {
        amount: amount.parse().expect("test: an amount"),
        reference: "r".into(),
        at: Utc::now(),
    }
}

#[test]
fn both_nodes_reach_the_same_price() {
    let two = Two::new();
    let mut payee = two.begin();
    let mut payer = payee.clone();
    assert!(payer.payable(Utc::now()).is_ok());
    assert_eq!(
        payer.apply(&Step::Paying(Utc::now()), CHECK).ok(),
        Some(true)
    );
    assert!(payer.payable(Utc::now()).is_err(), "it is being paid");
    let sent = two.sent(&payer, &two.payer);
    let received = two.received(&payer, &sent);
    assert!(
        payee.apply(&received, CHECK).is_err(),
        "nothing was sent yet"
    );
    for side in [&mut payer, &mut payee] {
        assert_eq!(side.apply(&sent, CHECK).ok(), Some(true));
        assert_eq!(side.state, State::Sent);
        assert!(side.price_point().is_none());
        assert_eq!(side.apply(&received, CHECK).ok(), Some(true));
        assert_eq!(side.apply(&received, CHECK).ok(), Some(false), "twice");
        assert_eq!(side.state, State::Done);
    }
    assert_eq!(payer.price_point(), payee.price_point());
    let point = payer.price_point().expect("test: a price");
    let price = point.read(CHECK).expect("test: read");
    assert_eq!(price.sent.to_string(), "901 EUR");
    assert_eq!(price.received.to_string(), "890 EUR");
}

#[test]
fn nobody_speaks_for_another() {
    let two = Two::new();
    let stranger = FalconIdentity::generate();
    let mut forged = two.asked(&two.request());
    forged.request = Statement::sign(&two.request(), &stranger).expect("test: sign");
    assert!(Exchange::begin(forged, CHECK).is_err());

    let mut exchange = two.begin();
    for not_the_payer in [&two.payee, &stranger] {
        let sent = two.sent(&exchange, not_the_payer);
        assert!(exchange.apply(&sent, CHECK).is_err());
    }
    let cancelled = two.cancelled(&exchange, &stranger);
    assert!(exchange.apply(&cancelled, CHECK).is_err());

    let Step::Sent(mut changed) = two.sent(&exchange, &two.payer) else {
        panic!("test: not a payment")
    };
    changed.text = changed.text.replace("901", "1");
    assert!(exchange.apply(&Step::Sent(changed), CHECK).is_err());
    assert_eq!(exchange.state, State::Open);
}

/// A statement about one exchange says nothing about another, and a second one cannot replace
/// the first.
#[test]
fn a_statement_is_for_one_exchange_and_stays() {
    let two = Two::new();
    let (mut one, other) = (two.begin(), two.begin());
    assert_ne!(one.id, other.id, "asked for at another time");
    assert!(one.apply(&two.sent(&other, &two.payer), CHECK).is_err());
    let first = two.sent(&one, &two.payer);
    assert_eq!(one.apply(&first, CHECK).ok(), Some(true));
    let second = two.sent(&one, &two.payer);
    assert!(one.apply(&second, CHECK).is_err(), "its time differs");
}

#[test]
fn money_that_left_counts_even_after_a_cancellation() {
    let two = Two::new();
    let mut payee = two.begin();
    let mut payer = payee.clone();
    let cancelled = two.cancelled(&payee, &two.payee);
    assert_eq!(payee.apply(&cancelled, CHECK).ok(), Some(true));
    assert_eq!(payee.state, State::Cancelled);

    assert_eq!(
        payer.apply(&Step::Paying(Utc::now()), CHECK).ok(),
        Some(true)
    );
    assert!(payer.apply(&cancelled, CHECK).is_err(), "too late");
    let sent = two.sent(&payer, &two.payer);
    assert_eq!(payee.apply(&sent, CHECK).ok(), Some(true));
    assert_eq!(payee.state, State::Sent);
}

#[test]
fn a_payment_that_failed_can_be_tried_again() {
    let two = Two::new();
    let mut payer = two.begin();
    let paying = Step::Paying(Utc::now());
    assert_eq!(payer.apply(&paying, CHECK).ok(), Some(true));
    assert!(payer.apply(&paying, CHECK).is_err(), "at the same time");
    let failed = Step::NotPaid("no money".into());
    assert_eq!(payer.apply(&failed, CHECK).ok(), Some(true));
    assert_eq!(payer.not_paid.as_deref(), Some("no money"));
    assert!(payer.payable(Utc::now()).is_ok());
    assert!(
        payer.payable(Utc::now() + Duration::hours(2)).is_err(),
        "it ended"
    );
}

#[test]
fn a_sandbox_and_money_do_not_meet() {
    let two = Two::new();
    let mut exchange = two.begin();
    let mut via = bank();
    via.money = false;
    let sent = Sent {
        request: exchange.id.clone(),
        moved: moved("901 EUR"),
        via,
    };
    let sent = Statement::sign(&sent, &two.payer).expect("test: sign");
    assert!(exchange.apply(&Step::Sent(sent), CHECK).is_err());
}

#[test]
fn a_request_that_makes_no_sense_is_refused() {
    let two = Two::new();
    let wrong: [fn(&mut Request); 5] = [
        |request| request.payer = request.payee.clone(),
        |request| request.payer = "someone".into(),
        |request| request.asset = "Gold bars".into(),
        |request| request.until = request.at,
        |request| request.until = request.at + Duration::days(91),
    ];
    for (which, change) in wrong.iter().enumerate() {
        let mut request = two.request();
        change(&mut request);
        let asked = two.asked(&request);
        assert!(Exchange::begin(asked, CHECK).is_err(), "{which}");
    }
}

#[test]
fn the_account_is_for_the_two_nodes_and_cannot_be_changed() {
    let two = Two::new();
    let mut elsewhere = two.asked(&two.request());
    elsewhere.details.account = "mine".into();
    assert!(Exchange::begin(elsewhere, CHECK).is_err());
    let strange = Details {
        account: "a\nb".into(),
        ..details()
    };
    let mut request = two.request();
    request.details = strange.hash();
    let mut asked = two.asked(&request);
    asked.details = strange;
    assert!(Exchange::begin(asked, CHECK).is_err(), "not plain text");

    let mut exchange = two.begin();
    let paid = exchange.payment().expect("test: a payment");
    assert_eq!(paid.account, "acc");
    let sent = two.sent(&exchange, &two.payer);
    let received = two.received(&exchange, &sent);
    for step in [sent, received] {
        assert_eq!(exchange.apply(&step, CHECK).ok(), Some(true));
    }
    let point = exchange.price_point().expect("test: a price");
    let public = Exchange::begin_public(point.asked, CHECK).expect("test: read");
    assert!(public.details.is_none() && public.payment().is_err());
}
