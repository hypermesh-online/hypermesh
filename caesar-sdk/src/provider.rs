// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! What a node asks of the provider that moves its owner's money.
//!
//! Caesar holds nothing. The payer's node has the payer's provider make a payment, the payee's
//! node asks the payee's provider what came, and each signs what its own provider said.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::amount::Amount;

/// A payment to make, or one that was made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Payment {
    /// One per payment. A provider that is asked for the same key again makes no second payment,
    /// but answers what became of the first.
    pub key: String,
    /// What the payee asks for.
    pub amount: Amount,
    /// Where it goes, as the payee's provider calls it: an account, an address, a link.
    pub account: String,
    /// What it is for, for the payee's statement.
    pub purpose: String,
}

/// Money that moved, as it stands in a provider's books.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Movement {
    /// What left the payer's account, with fees; or what the payee's account got.
    pub amount: Amount,
    /// The provider's own number for it.
    pub reference: String,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    /// The provider does not make this payment, and no money moved.
    #[error("the payment provider refused: {0}")]
    Refused(String),
    /// There was no answer, or none that can be read. Money may have moved.
    #[error("the payment provider did not say what became of it: {0}")]
    Unclear(String),
}

/// A bank, a card processor, a wallet: whatever moves the owner's money.
#[async_trait]
pub trait PaymentProvider: Send + Sync {
    fn name(&self) -> &str;

    /// Whether what it moves is money. A sandbox says no, and so does everything recorded with it.
    fn is_money(&self) -> bool;

    /// Make a payment from the owner's account, and say what left it.
    async fn pay(&self, payment: &Payment) -> Result<Movement, ProviderError>;

    /// What left the owner's account for this payment. `None` if it was never made.
    async fn paid(&self, payment: &Payment) -> Result<Option<Movement>, ProviderError>;

    /// What came into the owner's account for this payment. `None` if nothing has yet. `sent` is
    /// what the payer says about it, which proves nothing.
    async fn received(
        &self,
        payment: &Payment,
        sent: &Movement,
    ) -> Result<Option<Movement>, ProviderError>;
}
