// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Tells the other nodes what this one says about their exchanges, and asks the provider what
//! became of the payments. What does not work is tried again, less and less often.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use caesar::exchange::{Exchange, Received, State, Statement, Step};
use caesar_sdk::Movement;
use chrono::Utc;
use tokio::task::JoinSet;
use tokio::time::MissedTickBehavior;
use tracing::{debug, info};

use super::till::named;
use super::view::other_node;
use super::{Kept, PaymentDesk};
use crate::network::NetworkManager;

const ROUND: Duration = Duration::from_secs(1);
const FIRST_WAIT: Duration = Duration::from_secs(2);
const LONGEST_WAIT: Duration = Duration::from_secs(10 * 60);
/// How many errands are run at the same time.
const AT_ONCE: usize = 8;
/// A payment nobody is waiting for any more may still be on its way: the provider's program goes
/// on when the node is killed. Until then "never made" proves nothing.
const PAYING_TAKES: chrono::Duration = chrono::Duration::minutes(2);
/// How long the end of an exchange is told again after a restart.
const TELL_AGAIN: chrono::Duration = chrono::Duration::days(30);

/// What an exchange needs to go on.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Errand {
    /// Tell the other node this.
    Tell(Step),
    /// Ask the provider whether the payment was made.
    WasItPaid,
    /// Ask the provider whether the payment came, which was sent like this.
    HasItCome(Movement),
}

impl Kept {
    pub(super) fn new(exchange: Exchange) -> Self {
        Self {
            exchange,
            told: 0,
            busy: false,
            next: Instant::now(),
            wait: FIRST_WAIT,
            problem: None,
        }
    }

    /// One read from the chain, where nobody wrote down what the other node has heard.
    pub(super) fn reopened(exchange: Exchange, node: &str) -> Self {
        let mut kept = Self::new(exchange);
        let request = &kept.exchange.request;
        let answered = request.payer == node && kept.exchange.received.is_some();
        let is_old = request.until + TELL_AGAIN < Utc::now();
        if answered || is_old {
            kept.told = kept.exchange.said_by(node);
        }
        kept
    }

    /// Something happened: there is no reason to wait any more.
    pub(super) fn go_on(&mut self) {
        (self.next, self.wait) = (Instant::now(), FIRST_WAIT);
        self.problem = None;
    }

    fn try_later(&mut self, problem: Option<String>) {
        self.next = Instant::now() + self.wait;
        self.wait = (self.wait * 2).min(LONGEST_WAIT);
        if problem.is_some() {
            self.problem = problem;
        }
    }

    fn errand(&self, node: &str, is_there: impl Fn(&str) -> bool) -> Option<Errand> {
        let exchange = &self.exchange;
        if is_there(other_node(exchange, node)) {
            if let Some(step) = exchange.statement_by(node, self.told) {
                return Some(Errand::Tell(step));
            }
        }
        let pays = exchange.request.payer == node;
        match exchange.state {
            State::Paying if pays => Some(Errand::WasItPaid),
            State::Sent if !pays => {
                let sent = exchange.sent.as_ref()?;
                Some(Errand::HasItCome(sent.moved.clone()))
            }
            _ => None,
        }
    }
}

impl PaymentDesk {
    /// Run errands for as long as the node runs.
    pub async fn run_errands(self: Arc<Self>, network: Arc<NetworkManager>) {
        let mut rounds = tokio::time::interval(ROUND);
        rounds.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut running = JoinSet::new();
        loop {
            rounds.tick().await;
            while running.try_join_next().is_some() {}
            let peers: HashSet<_> = network.authenticated_peer_ids().await.into_iter().collect();
            let free = AT_ONCE.saturating_sub(running.len());
            for (id, errand) in self.due(&peers, free).await {
                let (desk, network) = (Arc::clone(&self), Arc::clone(&network));
                running.spawn(async move { desk.run(&network, &id, errand).await });
            }
        }
    }

    /// What can be done now. Whoever gets an errand has to run it.
    async fn due(&self, peers: &HashSet<String>, most: usize) -> Vec<(String, Errand)> {
        let now = Instant::now();
        let mut exchanges = self.exchanges.lock().await;
        let waiting = exchanges.by_id.values_mut();
        waiting
            .filter(|kept| !kept.busy && kept.next <= now)
            .filter_map(|kept| {
                let errand = kept.errand(self.node(), |node| peers.contains(node))?;
                Some((kept, errand))
            })
            .take(most)
            .map(|(kept, errand)| {
                kept.busy = true;
                (kept.exchange.id.clone(), errand)
            })
            .collect()
    }

    async fn run(&self, network: &NetworkManager, id: &str, errand: Errand) {
        let done = match &errand {
            Errand::Tell(step) => self.tell(network, id, step).await,
            Errand::WasItPaid => self.was_it_paid(id).await,
            Errand::HasItCome(sent) => self.has_it_come(id, sent).await,
        };
        let mut exchanges = self.exchanges.lock().await;
        let Ok(kept) = exchanges.find(id) else {
            return;
        };
        kept.busy = false;
        if let Err(e) = done {
            debug!("Exchange {id} does not go on: {e:#}");
            kept.try_later(Some(format!("{e:#}")));
        }
    }

    async fn tell(&self, network: &NetworkManager, id: &str, step: &Step) -> Result<()> {
        let node = {
            let mut exchanges = self.exchanges.lock().await;
            other_node(&exchanges.find(id)?.exchange, self.node()).to_string()
        };
        let answer = network.tell_about_exchange(&node, step).await?;
        answer.context("the other node does not accept it")?;
        let mut exchanges = self.exchanges.lock().await;
        let kept = exchanges.find(id)?;
        kept.told += 1;
        kept.go_on();
        Ok(())
    }

    pub(super) async fn was_it_paid(&self, id: &str) -> Result<()> {
        let provider = self.till.provider().await?;
        let payment = self.payment(id).await?;
        let answer = provider.paid(&payment).await?;
        let mut exchanges = self.exchanges.lock().await;
        let kept = exchanges.find(id)?;
        match answer {
            Some(moved) => self.has_sent(kept, &*provider, moved).await,
            None => {
                let since = kept.exchange.paying_since;
                if since.is_some_and(|since| Utc::now() < since + PAYING_TAKES) {
                    bail!("the provider has not paid it so far");
                }
                info!("Exchange {id} was not paid");
                let why = "the node stopped before it was paid".to_string();
                self.take(kept, Step::NotPaid(why)).await
            }
        }
    }

    pub(super) async fn has_it_come(&self, id: &str, sent: &Movement) -> Result<()> {
        let provider = self.till.provider().await?;
        let payment = self.payment(id).await?;
        let Some(moved) = provider.received(&payment, sent).await? else {
            bail!("the provider has not received it yet");
        };
        let mut exchanges = self.exchanges.lock().await;
        let kept = exchanges.find(id)?;
        let Some(answers) = kept.exchange.sent_id() else {
            bail!("nothing was sent");
        };
        info!("Received {} for exchange {id}", moved.amount);
        let received = Received {
            request: id.to_string(),
            sent: answers,
            moved,
            via: named(&*provider),
        };
        let received = Statement::sign(&received, &*self.identity)?;
        self.take(kept, Step::Received(received)).await
    }

    async fn payment(&self, id: &str) -> Result<caesar_sdk::Payment> {
        let mut exchanges = self.exchanges.lock().await;
        exchanges.find(id)?.exchange.payment()
    }
}
