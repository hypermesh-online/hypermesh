// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Payments between nodes, each through its owner's own provider.
//!
//! The [desk](PaymentDesk) keeps this node's [exchanges](caesar::exchange): it asks for money,
//! pays when its owner says so, and hears what the other nodes say. The [courier] tells them what
//! this node says, and asks the provider what became of a payment. Every step is on the node's
//! chain before it counts.
//!
//! The node holds no money and no key to any. What it signs is what its owner's provider told it.

mod courier;
mod ledger;
mod till;
mod view;

use hypermesh_lib::Why;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, ensure, Context, Result};
use caesar::exchange::{
    Asked, Cancelled, Details, Exchange, Request, Sent, State, Statement, Step,
};
use caesar::prices::{Market, Price, Prices};
use caesar_sdk::{Amount, Movement, PaymentProvider, ProviderError, Quantity};
use chrono::Utc;
use hypermesh_lib::NodeSigner;
use tokio::sync::{Mutex, MutexGuard};
use tracing::{info, warn};

use crate::blockchain::node_chain::NodeBlockchain;
use crate::identity::FalconIdentity;
use ledger::Ledger;
pub use till::PaymentConfig;
use till::{named, Till};
pub use view::ExchangeView;

const CHECK: caesar::exchange::SignatureCheck = FalconIdentity::verify_signature;
/// How many requests one peer may make in a day. Each takes room on this node's chain.
const REQUESTS_A_DAY: usize = 100;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

pub struct PaymentDesk {
    identity: Arc<FalconIdentity>,
    network: String,
    till: Till,
    ledger: Ledger,
    exchanges: Mutex<Exchanges>,
    prices: Mutex<KnownPrices>,
}

#[derive(Default)]
struct Exchanges {
    by_id: BTreeMap<String, Kept>,
    /// When each peer made its requests of the last day.
    requests: HashMap<String, VecDeque<Instant>>,
}

struct Kept {
    exchange: Exchange,
    /// How many of this node's statements the other node has accepted.
    told: usize,
    /// Somebody is asking the provider or the other node about it.
    busy: bool,
    /// When to try again what did not work.
    next: Instant,
    wait: Duration,
    /// Why it does not go on, for the owner to see.
    problem: Option<String>,
}

#[derive(Default)]
struct KnownPrices {
    prices: Prices,
    /// How far each asset chain has been read.
    seen: HashMap<[u8; 32], u64>,
}

/// What this node's owner wants to be paid for.
#[derive(Debug, Clone)]
pub struct Wish {
    pub payer: String,
    pub asset: String,
    pub quantity: Quantity,
    pub amount: Amount,
    pub publish: bool,
    pub note: String,
    pub valid_for: Duration,
}

impl PaymentDesk {
    /// Have `teller` run the provider's program, for a node that can start none itself.
    #[cfg(unix)]
    pub fn through(mut self, teller: Option<Arc<caesar_sdk::program::teller::Teller>>) -> Self {
        self.till.teller = teller;
        self
    }

    /// Open the desk with the exchanges on this node's chain.
    pub async fn open(
        config: PaymentConfig,
        network_id: &str,
        chain: Arc<NodeBlockchain>,
        identity: Arc<FalconIdentity>,
    ) -> Result<Self> {
        let desk = Self {
            ledger: Ledger::new(chain, &identity.node_id, CHECK)?,
            network: network_id.to_string(),
            till: Till::new(config),
            exchanges: Mutex::default(),
            prices: Mutex::default(),
            identity,
        };
        let known = desk.ledger.exchanges().await;
        let mut exchanges = desk.exchanges.lock().await;
        for exchange in known {
            desk.note_price(&exchange).await;
            let kept = Kept::reopened(exchange, desk.node());
            exchanges.by_id.insert(kept.exchange.id.clone(), kept);
        }
        desk.publish_missing(&exchanges).await;
        drop(exchanges);
        Ok(desk)
    }

    fn node(&self) -> &str {
        &self.identity.node_id
    }

    /// Ask another node for money.
    pub async fn ask(&self, wish: Wish) -> Result<ExchangeView> {
        let provider = self.till.provider().await?;
        let account = self.till.account();
        ensure!(
            !(account.is_empty() && provider.is_money()),
            "say where others pay you: set 'payments.account' in the configuration"
        );
        let at = Utc::now();
        let details = Details {
            account: account.to_string(),
            note: wish.note,
            salt: hex::encode(rand::random::<[u8; 32]>()),
        };
        let request = Request {
            network: self.network.clone(),
            payee: self.node().to_string(),
            payer: wish.payer,
            asset: wish.asset,
            quantity: wish.quantity,
            amount: wish.amount,
            details: details.hash(),
            via: named(&*provider),
            publish: wish.publish,
            at,
            until: at + chrono::Duration::from_std(wish.valid_for)?,
        };
        let request = Statement::sign(&request, &*self.identity)?;
        let asked = Asked { request, details };
        let exchange = Exchange::begin(asked.clone(), CHECK)?;
        let mut exchanges = self.exchanges.lock().await;
        self.begin(&mut exchanges, exchange, asked).await
    }

    async fn begin(
        &self,
        exchanges: &mut Exchanges,
        exchange: Exchange,
        asked: Asked,
    ) -> Result<ExchangeView> {
        self.ledger.write(&exchange.id, &Step::Asked(asked)).await?;
        let kept = Kept::new(exchange);
        let view = kept.view(self.node());
        exchanges.by_id.insert(kept.exchange.id.clone(), kept);
        Ok(view)
    }

    /// Pay what another node asked for. It goes on if whoever called this is gone.
    pub async fn pay(self: &Arc<Self>, id: &str) -> Result<ExchangeView> {
        let provider = self.till.provider().await?;
        let payment = {
            let mut exchanges = self.exchanges.lock().await;
            let kept = exchanges.find(id)?;
            let request = &kept.exchange.request;
            ensure!(
                request.payer == self.node(),
                "this node asked for it itself"
            );
            kept.exchange.payable(Utc::now())?;
            if provider.is_money() != request.via.money {
                bail!(
                    "'{}' of the payee and '{}' of this node do not go together: one moves money \
                     and the other does not",
                    request.via.name,
                    provider.name()
                );
            }
            let payment = kept.exchange.payment()?;
            self.take(kept, Step::Paying(Utc::now())).await?;
            kept.busy = true;
            payment
        };
        let desk = Arc::clone(self);
        let paying = tokio::spawn(async move {
            let answer = provider.pay(&payment).await;
            desk.after_paying(&payment.key, &*provider, answer).await
        });
        paying.await.context("paying was interrupted")?
    }

    async fn after_paying(
        &self,
        id: &str,
        provider: &dyn PaymentProvider,
        answer: Result<Movement, ProviderError>,
    ) -> Result<ExchangeView> {
        let mut exchanges = self.exchanges.lock().await;
        let kept = exchanges.find(id)?;
        kept.busy = false;
        match answer {
            Ok(moved) => self.has_sent(kept, provider, moved).await?,
            Err(ProviderError::Refused(why)) => {
                self.take(kept, Step::NotPaid(why.clone())).await?;
                bail!("nothing was paid: {}", ProviderError::Refused(why));
            }
            Err(unclear) => {
                kept.problem = Some(unclear.to_string());
                bail!("{unclear}. The node keeps asking; do not pay in another way until it knows");
            }
        }
        Ok(kept.view(self.node()))
    }

    async fn has_sent(
        &self,
        kept: &mut Kept,
        provider: &dyn PaymentProvider,
        moved: Movement,
    ) -> Result<()> {
        info!("Paid {} for exchange {}", moved.amount, kept.exchange.id);
        let sent = Sent {
            request: kept.exchange.id.clone(),
            moved,
            via: named(provider),
        };
        let sent = Statement::sign(&sent, &*self.identity)?;
        self.take(kept, Step::Sent(sent)).await?;
        Ok(())
    }

    /// Withdraw a request of this node, or decline one of another.
    pub async fn cancel(&self, id: &str) -> Result<ExchangeView> {
        let mut exchanges = self.exchanges.lock().await;
        let kept = exchanges.find(id)?;
        let cancelled = Cancelled {
            request: kept.exchange.id.clone(),
            at: Utc::now(),
        };
        let cancelled = Statement::sign(&cancelled, &*self.identity)?;
        self.take(kept, Step::Cancelled(cancelled)).await?;
        Ok(kept.view(self.node()))
    }

    /// Hear what `peer`, which proved who it is, says about an exchange.
    pub(crate) async fn hear(&self, peer: &str, step: Step) -> Result<()> {
        let said = match &step {
            Step::Asked(asked) => &asked.request,
            Step::Sent(said) | Step::Received(said) | Step::Cancelled(said) => said,
            Step::Paying(_) | Step::NotPaid(_) => bail!("only a node itself knows that"),
        };
        ensure!(said.author() == peer, "a node speaks only for itself");
        let mut exchanges = self.exchanges.lock().await;
        if let Step::Asked(asked) = &step {
            if !exchanges.by_id.contains_key(&said.id()) {
                return self.is_asked(&mut exchanges, peer, asked).await;
            }
        }
        let id = match &step {
            Step::Asked(_) => said.id(),
            _ => said.about()?,
        };
        let kept = exchanges.find(&id)?;
        self.take(kept, step).await?;
        Ok(())
    }

    async fn is_asked(&self, exchanges: &mut Exchanges, peer: &str, asked: &Asked) -> Result<()> {
        let exchange = Exchange::begin(asked.clone(), CHECK)?;
        let request = &exchange.request;
        ensure!(
            request.payer == self.node(),
            "it is addressed to another node"
        );
        ensure!(
            request.network == self.network,
            "it is about another network"
        );
        exchange.payable(Utc::now())?;
        exchanges.count_request(peer)?;
        info!("Node {peer} asks for {}", request.amount);
        self.begin(exchanges, exchange, asked.clone()).await?;
        Ok(())
    }

    /// Take a step: on the chain first, then in memory.
    async fn take(&self, kept: &mut Kept, step: Step) -> Result<()> {
        let mut next = kept.exchange.clone();
        if !next.apply(&step, CHECK)? {
            return Ok(());
        }
        self.ledger.write(&next.id, &step).await?;
        kept.exchange = next;
        kept.go_on();
        if kept.exchange.state == State::Done {
            self.note_price(&kept.exchange).await;
            self.publish(&kept.exchange).await;
        }
        Ok(())
    }

    /// An exchange whose steps are done is a price this node knows.
    async fn note_price(&self, exchange: &Exchange) {
        if let Some(Ok(price)) = exchange.price_point().map(|point| point.read(CHECK)) {
            self.prices.lock().await.prices.add(price);
        }
    }

    async fn publish(&self, exchange: &Exchange) {
        let Some(point) = exchange.price_point().filter(|_| exchange.request.publish) else {
            return;
        };
        let published = self.ledger.publish(&exchange.request.asset, &point).await;
        if let Err(e) = published {
            // The next start does it.
            warn!(
                "The price of exchange {} is not published: {e:#}",
                exchange.id
            );
        }
    }

    /// Publish what a crash or a full disk kept from being published.
    async fn publish_missing(&self, exchanges: &Exchanges) {
        let on_chain = self.ledger.new_prices(&mut HashMap::new()).await;
        for Kept { exchange, .. } in exchanges.by_id.values() {
            if !on_chain.iter().any(|price| price.exchange == exchange.id) {
                self.publish(exchange).await;
            }
        }
    }

    /// The exchanges of this node, the newest first.
    pub async fn exchanges(&self) -> Vec<ExchangeView> {
        let exchanges = self.exchanges.lock().await;
        let mut views: Vec<_> = exchanges
            .by_id
            .values()
            .map(|k| k.view(self.node()))
            .collect();
        views.sort_by_key(|view| std::cmp::Reverse(view.at));
        views
    }

    pub async fn exchange(&self, id: &str) -> Result<ExchangeView> {
        let mut exchanges = self.exchanges.lock().await;
        Ok(exchanges.find(id)?.view(self.node()))
    }

    /// What `asset` goes for, and the trades that say so, the newest first.
    pub async fn prices_of(&self, asset: &str) -> (Vec<Market>, Vec<Price>) {
        let known = self.known_prices().await;
        let trades = known.prices.of(asset).into_iter().cloned().collect();
        (known.prices.markets(asset), trades)
    }

    /// Everything this node knows a price of.
    pub async fn priced_assets(&self) -> Vec<String> {
        let known = self.known_prices().await;
        known
            .prices
            .assets()
            .into_iter()
            .map(String::from)
            .collect()
    }

    /// What `amount` is worth in grams of gold, going by what gold was traded for.
    pub async fn in_gold(&self, amount: &Amount, money: bool) -> Option<String> {
        let known = self.known_prices().await;
        let grams = known.prices.in_gold(amount, money)?;
        Some(grams.0.round_dp(6).normalize().to_string())
    }

    async fn known_prices(&self) -> MutexGuard<'_, KnownPrices> {
        let mut known = self.prices.lock().await;
        let KnownPrices { prices, seen } = &mut *known;
        let new = self.ledger.new_prices(seen).await;
        let ours = new
            .into_iter()
            .filter(|price| price.network == self.network);
        ours.for_each(|price| prices.add(price));
        known
    }

    /// The provider payments go through: its name, and whether it moves money.
    pub async fn provider(&self) -> Result<caesar::exchange::Provider> {
        Ok(named(&*self.till.provider().await?))
    }
}

impl Exchanges {
    /// The exchange with this id, or the only one whose id begins so.
    fn find(&mut self, id: &str) -> Result<&mut Kept> {
        ensure!(
            id.len() >= 8,
            "an exchange is named by its id, or 8 characters of it"
        );
        let mut found = self.by_id.range_mut(id.to_string()..);
        let begins = |entry: &(&String, &mut Kept)| entry.0.starts_with(id);
        let Some((_, kept)) = found.next().filter(begins) else {
            return Err(Why::NotFound.says(format!("this node knows no exchange {id}")));
        };
        ensure!(
            !found.next().as_ref().is_some_and(begins),
            "{id} fits more than one exchange"
        );
        Ok(kept)
    }

    fn count_request(&mut self, peer: &str) -> Result<()> {
        let made = self.requests.entry(peer.to_string()).or_default();
        while made.front().is_some_and(|at| at.elapsed() > DAY) {
            made.pop_front();
        }
        ensure!(
            made.len() < REQUESTS_A_DAY,
            "this node takes {REQUESTS_A_DAY} requests a day from one node"
        );
        made.push_back(Instant::now());
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests/desk.rs"]
mod tests;
