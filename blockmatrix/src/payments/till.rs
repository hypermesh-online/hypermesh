// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The provider that this node's owner pays and is paid through.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{ensure, Result};
use caesar::exchange::Provider;
#[cfg(unix)]
use caesar_sdk::program::teller::Teller;
use caesar_sdk::{PaymentProvider, Program, Sandbox};
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;

/// `[payments]` in the node's configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PaymentConfig {
    /// `sandbox`, which moves nothing, or the path of a program that moves the owner's money.
    pub provider: String,
    /// Where others pay this node's owner, as the provider calls it.
    pub account: String,
}

impl PaymentConfig {
    /// The program that moves the owner's money, if there is one.
    pub fn program(&self) -> Option<PathBuf> {
        (self.provider != Sandbox::NAME).then(|| PathBuf::from(&self.provider))
    }
}

impl Default for PaymentConfig {
    fn default() -> Self {
        Self {
            provider: Sandbox::NAME.to_string(),
            account: String::new(),
        }
    }
}

pub(super) struct Till {
    config: PaymentConfig,
    /// Opened when it is first needed, so that a node starts without it.
    provider: OnceCell<Arc<dyn PaymentProvider>>,
    /// Runs the program, if this node may not.
    #[cfg(unix)]
    pub(super) teller: Option<Arc<Teller>>,
}

impl Till {
    pub(super) fn new(config: PaymentConfig) -> Self {
        Self {
            config,
            provider: OnceCell::new(),
            #[cfg(unix)]
            teller: None,
        }
    }

    pub(super) async fn provider(&self) -> Result<Arc<dyn PaymentProvider>> {
        let open = || async {
            let provider: Arc<dyn PaymentProvider> = match self.config.program() {
                None => Arc::new(Sandbox),
                Some(program) => {
                    ensure!(
                        program.is_absolute(),
                        "'payments.provider' is '{}': it takes 'sandbox' or the whole path of a program",
                        program.display()
                    );
                    #[cfg(unix)]
                    if let Some(teller) = self.teller.clone() {
                        let program = Program::open_through(&program, teller).await?;
                        return Ok(Arc::new(program) as Arc<dyn PaymentProvider>);
                    }
                    Arc::new(Program::open(&program).await?)
                }
            };
            anyhow::Ok(provider)
        };
        self.provider.get_or_try_init(open).await.cloned()
    }

    pub(super) fn account(&self) -> &str {
        &self.config.account
    }
}

/// How a statement names a provider.
pub(super) fn named(provider: &dyn PaymentProvider) -> Provider {
    Provider {
        name: provider.name().to_string(),
        money: provider.is_money(),
    }
}
