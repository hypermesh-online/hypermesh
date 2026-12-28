// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! A provider for trying things out. It has no accounts and moves nothing.

use async_trait::async_trait;
use chrono::Utc;
use rust_decimal::Decimal;

use crate::amount::Amount;
use crate::provider::{Movement, Payment, PaymentProvider, ProviderError};

/// What a transfer costs here, in thousandths, so that what is sent and what is received differ.
const FEE: Decimal = Decimal::from_parts(10, 0, 0, false, 3);

/// Says of every payment that it was made, and of every payment stated to have been sent that it
/// came, less a fee of 1 %.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sandbox;

impl Sandbox {
    pub const NAME: &'static str = "sandbox";
}

#[async_trait]
impl PaymentProvider for Sandbox {
    fn name(&self) -> &str {
        Self::NAME
    }

    fn is_money(&self) -> bool {
        false
    }

    async fn pay(&self, payment: &Payment) -> Result<Movement, ProviderError> {
        Ok(Movement {
            amount: payment.amount.clone(),
            reference: format!("not-money-{}", payment.key),
            at: Utc::now(),
        })
    }

    /// It keeps no books. A payment here is made in the moment it is asked for, so one that a
    /// node does not remember was not made.
    async fn paid(&self, _: &Payment) -> Result<Option<Movement>, ProviderError> {
        Ok(None)
    }

    async fn received(
        &self,
        payment: &Payment,
        sent: &Movement,
    ) -> Result<Option<Movement>, ProviderError> {
        let left = sent.amount.value() * (Decimal::ONE - FEE);
        let amount = Amount::new(left.round_dp(8), sent.amount.currency())
            .map_err(|e| ProviderError::Refused(e.to_string()))?;
        Ok(Some(Movement {
            amount,
            reference: format!("not-money-{}", payment.key),
            at: Utc::now(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn it_takes_a_fee_and_says_that_it_is_not_money() {
        let payment = Payment {
            key: "k".into(),
            amount: "900 EUR".parse().expect("test: an amount"),
            account: "b".into(),
            purpose: "gold".into(),
        };
        let sent = Sandbox.pay(&payment).await.expect("test: pay");
        assert_eq!(sent.amount, payment.amount);
        assert!(sent.reference.starts_with("not-money-"));
        let came = Sandbox.received(&payment, &sent).await;
        let came = came.expect("test: asked").expect("test: came");
        assert_eq!(came.amount.to_string(), "891 EUR");
        assert!(!Sandbox.is_money());
    }
}
