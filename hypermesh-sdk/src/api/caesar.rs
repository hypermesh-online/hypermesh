// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Payments between nodes, through each owner's own provider, and the prices they show.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::client::HyperMeshClient;
use crate::error::SdkError;

/// An amount of money.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Amount {
    /// A decimal number.
    pub value: String,
    pub currency: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quantity {
    /// A decimal number.
    pub value: String,
    pub unit: String,
}

/// Money that moved, as it stands in a provider's books.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Movement {
    pub amount: Amount,
    /// The provider's own number for it.
    pub reference: String,
    pub at: String,
}

/// What to ask for.
#[derive(Debug, Clone, Default)]
pub struct Request<'a> {
    /// The node that is to pay.
    pub from: &'a str,
    /// What it gets, by the name its prices are kept under: `gold`, an asset's id.
    pub asset: &'a str,
    /// How much of it, like `10 g`.
    pub quantity: &'a str,
    /// What is asked for it, like `900 EUR`.
    pub amount: &'a str,
    /// Let everybody see the price once it is paid.
    pub publish: bool,
    pub note: &'a str,
    /// How long it can be paid, in whole minutes. A day unless given.
    pub valid_for: Option<Duration>,
}

/// A request, and what became of it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Exchange {
    pub id: String,
    /// Whether this node pays, or is paid.
    pub pays: bool,
    /// The other node.
    pub with: String,
    pub asset: String,
    pub quantity: Quantity,
    pub amount: Amount,
    /// `open`, `ended`, `paying`, `sent`, `done` or `cancelled`.
    pub state: String,
    pub account: String,
    pub provider: String,
    /// `false`: it goes through a sandbox, and no money moves.
    pub money: bool,
    pub publish: bool,
    pub note: String,
    pub at: String,
    pub until: String,
    /// What left the payer's account.
    pub sent: Option<Movement>,
    /// What came into the payee's.
    pub received: Option<Movement>,
    /// Whether the other node has heard all that this one says.
    pub told: bool,
    /// Why it does not go on.
    pub problem: Option<String>,
}

/// One exchange as a price.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Price {
    pub exchange: String,
    pub quantity: Quantity,
    /// What it cost the payer.
    pub sent: Amount,
    /// What it brought the payee.
    pub received: Amount,
    pub at: String,
    pub payer: String,
    pub payee: String,
    pub money: bool,
    pub published: bool,
}

/// What one unit of something goes for in one currency.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Market {
    pub unit: String,
    pub currency: String,
    /// `false`: these trades went through a sandbox.
    pub money: bool,
    /// The middle one of the latest trades, one for each pair of nodes.
    pub typical: String,
    pub last: String,
    pub lowest: String,
    pub highest: String,
    pub trades: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Prices {
    pub markets: Vec<Market>,
    /// The newest first.
    pub trades: Vec<Price>,
}

/// See [`HyperMeshClient::caesar`].
#[derive(Debug, Clone, Copy)]
pub struct CaesarApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl CaesarApi<'_> {
    /// Ask another node for money. It is told as soon as it is connected.
    pub async fn request(self, request: &Request<'_>) -> Result<Exchange, SdkError> {
        let minutes = request.valid_for.map(|time| time.as_secs().div_ceil(60));
        let params = json!({
            "from": request.from, "asset": request.asset, "quantity": request.quantity,
            "amount": request.amount, "publish": request.publish, "note": request.note,
            "valid_minutes": minutes,
        });
        self.client.call("caesar.request", params).await
    }

    /// Pay a request through this node's provider. If the reply is lost, ask [`Self::show`] what
    /// became of it.
    pub async fn pay(self, id: &str) -> Result<Exchange, SdkError> {
        self.client.call("caesar.pay", json!({ "id": id })).await
    }

    /// Withdraw a request of this node, or decline one of another.
    pub async fn cancel(self, id: &str) -> Result<Exchange, SdkError> {
        self.client.call("caesar.cancel", json!({ "id": id })).await
    }

    pub async fn show(self, id: &str) -> Result<Exchange, SdkError> {
        self.client.call("caesar.show", json!({ "id": id })).await
    }

    /// All of them, the newest first.
    pub async fn list(self) -> Result<Vec<Exchange>, SdkError> {
        let client = self.client;
        client
            .call_list("caesar.list", json!({}), "exchanges")
            .await
    }

    /// What `asset` goes for, and the latest 20 trades that say so.
    pub async fn prices(self, asset: &str) -> Result<Prices, SdkError> {
        let params = json!({ "asset": asset });
        self.client.call("caesar.prices", params).await
    }
}
