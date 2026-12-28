// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! `caesar`: ask another node for money, pay one, and see what things went for.

use anyhow::Result;
use clap::Subcommand;
use serde_json::json;

use super::connect::service_ipc_call;

#[derive(Subcommand, Debug)]
pub enum CaesarAction {
    /// Show through whom this node pays, and what waits
    Overview,
    /// Ask a node to pay for something
    Request {
        /// The node that is to pay
        #[clap(long, value_name = "NODE ID")]
        from: String,
        /// How much is asked for, like "900 EUR"
        #[clap(long)]
        amount: String,
        /// How much it gets, like "10 g"
        #[clap(long)]
        quantity: String,
        /// What it gets, by the name its prices are kept under, like gold
        asset: String,
        /// Let everybody see the price once it is paid
        #[clap(long)]
        publish: bool,
        #[clap(long, default_value = "")]
        note: String,
        /// How long it can be paid [default: a day]
        #[clap(long, value_name = "MINUTES")]
        valid: Option<u64>,
    },
    /// Pay a request
    Pay {
        /// Its id, or the first 8 characters or more
        id: String,
    },
    /// Withdraw a request of this node, or decline one of another
    Cancel { id: String },
    /// List requests and payments, the newest first
    List,
    /// Show one of them
    Show { id: String },
    /// Show what something goes for, and the trades that say so
    Prices {
        asset: String,
        /// How many trades to show
        #[clap(long, default_value = "20")]
        limit: u32,
    },
}

pub(crate) async fn dispatch(action: CaesarAction, json: bool) -> Result<()> {
    let (method, params) = match action {
        CaesarAction::Overview => ("caesar.overview", json!({})),
        CaesarAction::Request {
            from,
            amount,
            quantity,
            asset,
            publish,
            note,
            valid,
        } => {
            let params = json!({
                "from": from, "amount": amount, "quantity": quantity, "asset": asset,
                "publish": publish, "note": note, "valid_minutes": valid,
            });
            ("caesar.request", params)
        }
        CaesarAction::Pay { id } => ("caesar.pay", json!({ "id": id })),
        CaesarAction::Cancel { id } => ("caesar.cancel", json!({ "id": id })),
        CaesarAction::List => ("caesar.list", json!({})),
        CaesarAction::Show { id } => ("caesar.show", json!({ "id": id })),
        CaesarAction::Prices { asset, limit } => {
            ("caesar.prices", json!({ "asset": asset, "limit": limit }))
        }
    };
    service_ipc_call(method, params, json).await
}
