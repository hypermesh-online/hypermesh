// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! An exchange: goods go one way, money the other, and nothing goes through Caesar.
//!
//! The payee asks for an amount. The payer's provider sends, and the payer signs what left. The
//! payee's provider receives, and the payee signs what came. The three statements together are a
//! [price point](crate::prices::PricePoint): what the goods cost the one and brought the other.
//!
//! Both nodes keep the exchange as the [steps](Step) it took, and [`Exchange::apply`] says which
//! step may follow, whether it was taken here, came from the other node, or is read again at start.

mod statement;

use anyhow::{bail, ensure, Result};
use caesar_sdk::{Amount, Movement, Payment, Quantity};
use chrono::{DateTime, Duration, Utc};
use hypermesh_lib::ids::is_hash;
use serde::{Deserialize, Serialize};

use crate::prices::PricePoint;
pub use statement::{SignatureCheck, Statement};

/// The longest time a request can be paid.
const LONGEST_VALID: Duration = Duration::days(90);
/// How far two nodes' clocks may be apart.
const CLOCKS_APART: Duration = Duration::minutes(5);
const LONGEST_TEXT: usize = 256;

/// The payee: what it gives, and what it asks for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub network: String,
    pub payee: String,
    pub payer: String,
    /// What changes hands, by the name its prices are kept under: `gold`, an asset's id.
    pub asset: String,
    pub quantity: Quantity,
    pub amount: Amount,
    /// The hash of the [`Details`], which are not part of a published price.
    pub details: String,
    pub via: Provider,
    /// Whether everybody may see the price once it is paid. Who pays agrees to it.
    pub publish: bool,
    pub at: DateTime<Utc>,
    pub until: DateTime<Utc>,
}

/// The part of a request that only its two nodes see.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    /// Where to send it, as the payee's provider calls it.
    pub account: String,
    pub note: String,
    /// Random, so that nobody finds the account by trying. It also makes two requests for the same
    /// thing different ones.
    pub salt: String,
}

/// A request as the payer gets it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub request: Statement,
    pub details: Details,
}

/// Through whom one side sends or receives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provider {
    pub name: String,
    /// Whether it moves money. A sandbox does not.
    pub money: bool,
}

/// The payer: what left its account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub request: String,
    pub moved: Movement,
    pub via: Provider,
}

/// The payee: what came into its account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Received {
    pub request: String,
    /// The payer's statement that it answers.
    pub sent: String,
    pub moved: Movement,
    pub via: Provider,
}

/// Either: that nothing is to be paid any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cancelled {
    pub request: String,
    pub at: DateTime<Utc>,
}

/// One step of an exchange, as a node writes it down.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Asked(Asked),
    /// The payer's node is about to have its provider pay. Written before it does, so that after a
    /// crash the node knows to ask what became of it. It stays on that node.
    Paying(DateTime<Utc>),
    /// The provider did not pay. It stays on the payer's node.
    NotPaid(String),
    Sent(Statement),
    Received(Statement),
    Cancelled(Statement),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Asked for, and not paid.
    Open,
    Paying,
    /// It left the payer; the payee has not confirmed it.
    Sent,
    /// Both have said what moved.
    Done,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct Exchange {
    /// The hash of the request.
    pub id: String,
    pub request: Request,
    /// None, if it was read from a published price.
    pub details: Option<Details>,
    pub state: State,
    /// Since when the payer's node waits for its provider.
    pub paying_since: Option<DateTime<Utc>>,
    /// Why the last attempt to pay failed.
    pub not_paid: Option<String>,
    pub sent: Option<Sent>,
    pub received: Option<Received>,
    asked: Statement,
    sent_statement: Option<Statement>,
    received_statement: Option<Statement>,
    cancelled_statement: Option<Statement>,
}

impl Details {
    pub fn hash(&self) -> String {
        let mut hasher = blake3::Hasher::new_derive_key("caesar 2026-12-28 details of a request");
        for text in [&self.account, &self.note, &self.salt] {
            hasher.update(&(text.len() as u64).to_le_bytes());
            hasher.update(text.as_bytes());
        }
        hasher.finalize().to_hex().to_string()
    }

    fn check(&self) -> Result<()> {
        [&self.account, &self.note, &self.salt]
            .into_iter()
            .try_for_each(|text| check_text(text))
    }
}

fn check_text(text: &str) -> Result<()> {
    ensure!(
        text.len() <= LONGEST_TEXT && !text.chars().any(char::is_control),
        "'{}' is too long or not plain text",
        text.escape_debug()
    );
    Ok(())
}

impl Request {
    fn check(&self) -> Result<()> {
        ensure!(
            is_hash(&self.payee) && is_hash(&self.payer) && self.payee != self.payer,
            "a request is from one node to another"
        );
        ensure!(
            is_asset_name(&self.asset),
            "'{}' is not a name for goods: up to 128 small letters, digits and . _ - / :",
            self.asset
        );
        check_text(&self.via.name)?;
        let valid = self.until - self.at;
        ensure!(
            valid > Duration::zero() && valid <= LONGEST_VALID,
            "a request is valid for 90 days at most"
        );
        Ok(())
    }
}

/// `false`, for a step taken before; or an error if it was another one.
fn is_same(given: &Statement, held: &Statement) -> Result<bool> {
    // A signature differs each time one signs the same.
    ensure!(
        given.text == held.text,
        "the node said something else before"
    );
    Ok(false)
}

/// Whether prices can be kept under `name`.
pub fn is_asset_name(name: &str) -> bool {
    let first = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    (1..=128).contains(&name.len())
        && name.starts_with(first)
        && name.chars().all(|c| first(c) || "._-/:".contains(c))
}

impl Exchange {
    /// The exchange that `asked` begins, for one of its two nodes.
    pub fn begin(asked: Asked, check: SignatureCheck) -> Result<Self> {
        let mut exchange = Self::begin_public(asked.request, check)?;
        asked.details.check()?;
        ensure!(
            asked.details.hash() == exchange.request.details,
            "the details are not those of the request"
        );
        exchange.details = Some(asked.details);
        Ok(exchange)
    }

    /// The exchange that `asked` begins, for everybody else, if the payee named in it signed it.
    pub fn begin_public(asked: Statement, check: SignatureCheck) -> Result<Self> {
        let request: Request = asked.read(&asked.author(), check)?;
        ensure!(
            request.payee == asked.author(),
            "a request is signed by the node that asks"
        );
        request.check()?;
        Ok(Self {
            id: asked.id(),
            request,
            details: None,
            state: State::Open,
            paying_since: None,
            not_paid: None,
            sent: None,
            received: None,
            asked,
            sent_statement: None,
            received_statement: None,
            cancelled_statement: None,
        })
    }

    /// Take a step. `false` if it was taken before, and an error if it cannot follow.
    pub fn apply(&mut self, step: &Step, check: SignatureCheck) -> Result<bool> {
        match step {
            Step::Asked(asked) => is_same(&asked.request, &self.asked),
            Step::Paying(since) => {
                ensure!(self.state == State::Open, "{}", self.not_payable());
                (self.state, self.paying_since) = (State::Paying, Some(*since));
                Ok(true)
            }
            Step::NotPaid(why) => {
                ensure!(self.state == State::Paying, "nothing is being paid");
                (self.state, self.paying_since) = (State::Open, None);
                self.not_paid = Some(why.clone());
                Ok(true)
            }
            Step::Sent(statement) => self.sent(statement, check),
            Step::Received(statement) => self.received(statement, check),
            Step::Cancelled(statement) => self.cancelled(statement, check),
        }
    }

    /// Money that left has left, also if the payee had cancelled in the meantime.
    fn sent(&mut self, statement: &Statement, check: SignatureCheck) -> Result<bool> {
        if let Some(held) = &self.sent_statement {
            return is_same(statement, held);
        }
        let sent: Sent = statement.read(&self.request.payer, check)?;
        self.is_about_this(&sent.request)?;
        ensure!(
            sent.via.money == self.request.via.money,
            "one side pays with money and the other does not"
        );
        self.state = State::Sent;
        (self.paying_since, self.not_paid) = (None, None);
        self.sent = Some(sent);
        self.sent_statement = Some(statement.clone());
        Ok(true)
    }

    fn received(&mut self, statement: &Statement, check: SignatureCheck) -> Result<bool> {
        if let Some(held) = &self.received_statement {
            return is_same(statement, held);
        }
        let Some(sent) = &self.sent_statement else {
            bail!("nothing was sent yet");
        };
        let received: Received = statement.read(&self.request.payee, check)?;
        self.is_about_this(&received.request)?;
        ensure!(received.sent == sent.id(), "it answers another payment");
        ensure!(
            received.via.money == self.request.via.money,
            "the payee receives through another kind of provider than it asked for"
        );
        self.state = State::Done;
        self.received = Some(received);
        self.received_statement = Some(statement.clone());
        Ok(true)
    }

    fn cancelled(&mut self, statement: &Statement, check: SignatureCheck) -> Result<bool> {
        let author = statement.author();
        ensure!(
            author == self.request.payee || author == self.request.payer,
            "only the two nodes of an exchange can cancel it"
        );
        let cancelled: Cancelled = statement.read(&author, check)?;
        self.is_about_this(&cancelled.request)?;
        match self.state {
            State::Cancelled => Ok(false),
            State::Open => {
                self.state = State::Cancelled;
                self.cancelled_statement = Some(statement.clone());
                Ok(true)
            }
            State::Paying | State::Sent | State::Done => bail!("{}", self.not_payable()),
        }
    }

    fn is_about_this(&self, request: &str) -> Result<()> {
        ensure!(
            request == self.id,
            "the statement is about another exchange"
        );
        Ok(())
    }

    /// Whether it can be paid at `now`.
    pub fn payable(&self, now: DateTime<Utc>) -> Result<()> {
        ensure!(self.state == State::Open, "{}", self.not_payable());
        ensure!(
            now < self.request.until,
            "the request ended {}",
            self.request.until
        );
        ensure!(
            self.request.at < now + CLOCKS_APART,
            "the request is from the future: check the clocks of both nodes"
        );
        Ok(())
    }

    fn not_payable(&self) -> &'static str {
        match self.state {
            State::Open => "it is not paid yet",
            State::Paying => "it is being paid",
            State::Sent | State::Done => "it is paid",
            State::Cancelled => "it is cancelled",
        }
    }

    /// What the payer's provider is told to do, and the payee's asked about.
    pub fn payment(&self) -> Result<Payment> {
        let Some(details) = &self.details else {
            bail!("only the two nodes of an exchange know where to pay");
        };
        Ok(Payment {
            key: self.id.clone(),
            amount: self.request.amount.clone(),
            account: details.account.clone(),
            purpose: format!("{} {}", self.request.quantity, self.request.asset),
        })
    }

    /// How many statements `node` has made that the other node needs.
    pub fn said_by(&self, node: &str) -> usize {
        self.said(node).count()
    }

    /// The `nth` of them.
    pub fn statement_by(&self, node: &str, nth: usize) -> Option<Step> {
        self.said(node).nth(nth)
    }

    fn said(&self, node: &str) -> impl Iterator<Item = Step> {
        let is_payee = node == self.request.payee;
        let asked = self.details.clone().filter(|_| is_payee).map(|details| {
            let request = self.asked.clone();
            Step::Asked(Asked { request, details })
        });
        let sent = self.sent_statement.clone().filter(|_| !is_payee);
        let received = self.received_statement.clone().filter(|_| is_payee);
        let cancelled = self.cancelled_statement.clone();
        let is_cancelled = self.state == State::Cancelled;
        let cancelled = cancelled.filter(|by| is_cancelled && by.author() == node);
        let all = [
            asked,
            sent.map(Step::Sent),
            received.map(Step::Received),
            cancelled.map(Step::Cancelled),
        ];
        all.into_iter().flatten()
    }

    /// The payer's statement of what it sent, by its hash.
    pub fn sent_id(&self) -> Option<String> {
        self.sent_statement.as_ref().map(Statement::id)
    }

    /// What the exchange says about the price, once both sides have spoken.
    pub fn price_point(&self) -> Option<PricePoint> {
        Some(PricePoint {
            asked: self.asked.clone(),
            sent: self.sent_statement.clone()?,
            received: self.received_statement.clone()?,
        })
    }
}

#[cfg(test)]
#[path = "tests/exchange.rs"]
mod tests;
