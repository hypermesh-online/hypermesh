// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Exchanges and prices as they stand on asset chains.
//!
//! Each exchange is an asset of this node, one entry for each step, and stays here. A published
//! price is an entry of an asset that lists prices, which peers see.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{anyhow, ensure, Context, Result};
use caesar::exchange::{Exchange, SignatureCheck, Step};
use caesar::prices::{Price, PricePoint};
use chrono::{Duration, Utc};
use tracing::{debug, warn};
use trustchain::proof_of_state::{StateProof, StateProofOps};

use crate::assets::core::{AssetCategory, AssetData, NetworkScope, NodeFingerprint};
use crate::assets::AssetRegistration;
use crate::blockchain::block::{BlockAssetEntry, StoragePointer};
use crate::blockchain::node_chain::NodeBlockchain;
use crate::blockchain::present::{author, Presents};

/// How many prices one asset lists. Peers keep a limited number of entries for each.
const PRICES_IN_ONE: u64 = 64;
const LARGEST_ENTRY: usize = 64 * 1024;
/// How far ahead a price may lie, for clocks that differ.
const CLOCKS_APART: Duration = Duration::minutes(5);

pub(super) struct Ledger {
    chain: Arc<NodeBlockchain>,
    node: NodeFingerprint,
    check: SignatureCheck,
}

impl Ledger {
    pub(super) fn new(
        chain: Arc<NodeBlockchain>,
        node_id: &str,
        check: SignatureCheck,
    ) -> Result<Self> {
        Ok(Self {
            chain,
            node: NodeFingerprint(hash_of(node_id)?),
            check,
        })
    }

    /// Write down a step of the exchange `id`.
    pub(super) async fn write(&self, id: &str, step: &Step) -> Result<()> {
        let text = serde_json::to_string(step).context("write the step")?;
        let entry = |scope| {
            let data = AssetData {
                config: id.as_bytes().to_vec(),
                definition: blake3::hash(text.as_bytes()).as_bytes().to_vec(),
                metadata: Vec::new(),
            };
            AssetRegistration::from_asset_data(&data, scope, AssetCategory::exchange())
        };
        self.append(hash_of(id)?, entry(self.scope()), text.clone())
            .await
    }

    /// The exchanges this node has taken part in, as far as their steps took them.
    pub(super) async fn exchanges(&self) -> Vec<Exchange> {
        let mut exchanges = Vec::new();
        for (asset, _) in self.chain.asset_heads(Presents::Own).await {
            let entries = self.chain.asset_lineage(&asset).await.entries;
            let is_exchange = |entry: &BlockAssetEntry| {
                entry.registration.category == AssetCategory::exchange()
                    && author(entry) == hex::encode(self.node.0)
            };
            if !entries.first().is_some_and(is_exchange) {
                continue;
            }
            match self.replay(&entries) {
                Ok(exchange) => exchanges.push(exchange),
                Err(e) => warn!("Exchange {} is unreadable: {e:#}", hex::encode(asset)),
            }
        }
        exchanges
    }

    fn replay(&self, entries: &[BlockAssetEntry]) -> Result<Exchange> {
        let mut steps = entries.iter().map(text_of).map(|text| {
            let step: Step = serde_json::from_str(text?)?;
            anyhow::Ok(step)
        });
        let first = steps.next().context("it has no steps")??;
        let Step::Asked(asked) = first else {
            return Err(anyhow!("it does not begin with a request"));
        };
        let mut exchange = Exchange::begin(asked, self.check)?;
        for step in steps {
            exchange.apply(&step?, self.check)?;
        }
        Ok(exchange)
    }

    /// Let everybody see a price.
    pub(super) async fn publish(&self, asset: &str, point: &PricePoint) -> Result<()> {
        let text = serde_json::to_string(point).context("write the price")?;
        let mut number = 0;
        let (list, is_first) = loop {
            let list = self.price_list(asset, number);
            match self.chain.asset_lineage(&list.content_hash).await.len() as u64 {
                0 => break (list, true),
                full if full >= PRICES_IN_ONE => number += 1,
                _ => break (list, false),
            }
        };
        let registration = if is_first {
            list.clone()
        } else {
            let data = AssetData {
                config: asset.as_bytes().to_vec(),
                definition: blake3::hash(text.as_bytes()).as_bytes().to_vec(),
                metadata: Vec::new(),
            };
            AssetRegistration::from_asset_data(&data, self.scope(), AssetCategory::price())
        };
        self.append(list.content_hash, registration, text).await
    }

    /// The asset that lists this node's prices of `asset`, the `number`th one.
    fn price_list(&self, asset: &str, number: u32) -> AssetRegistration {
        let data = AssetData {
            config: asset.as_bytes().to_vec(),
            definition: b"caesar_prices".to_vec(),
            metadata: number.to_string().into_bytes(),
        };
        AssetRegistration::from_asset_data(&data, self.scope(), AssetCategory::price())
    }

    /// The published prices, this node's and its peers', that are new since `seen` was filled.
    pub(super) async fn new_prices(&self, seen: &mut HashMap<[u8; 32], u64>) -> Vec<Price> {
        let mut prices = Vec::new();
        for (asset, head) in self.chain.asset_heads(Presents::OwnAndReceived).await {
            let from = match seen.insert(asset, head) {
                Some(before) if before == head => continue,
                Some(before) => before + 1,
                None => 0,
            };
            let entries = self.chain.asset_lineage(&asset).await.entries;
            let new = entries.iter().filter(|entry| {
                entry.asset_seq() >= from && entry.registration.category == AssetCategory::price()
            });
            for entry in new {
                match self.read_price(entry) {
                    Ok(price) => prices.push(price),
                    Err(e) => debug!("A price of node {} does not count: {e:#}", author(entry)),
                }
            }
        }
        prices
    }

    fn read_price(&self, entry: &BlockAssetEntry) -> Result<Price> {
        let point: PricePoint = serde_json::from_str(text_of(entry)?)?;
        let price = point.read(self.check)?;
        ensure!(price.published, "its nodes did not agree to publish it");
        ensure!(
            price.at < Utc::now() + CLOCKS_APART,
            "it is from the future"
        );
        Ok(price)
    }

    fn scope(&self) -> NetworkScope {
        NetworkScope::Private(self.node.clone())
    }

    async fn append(
        &self,
        asset: [u8; 32],
        registration: AssetRegistration,
        path: String,
    ) -> Result<()> {
        let proof = StateProof::generate_from_network(&hex::encode(self.node.0)).await?;
        let pointer = StoragePointer::Local { path };
        let entry = BlockAssetEntry::new_bound(asset, &proof, pointer, registration);
        let added = self.chain.add_block(vec![entry]).await;
        added.map_err(|e| anyhow!("the chain refused it: {e}"))?;
        Ok(())
    }
}

fn text_of(entry: &BlockAssetEntry) -> Result<&str> {
    match &entry.storage_pointer {
        StoragePointer::Local { path } if path.len() <= LARGEST_ENTRY => Ok(path),
        _ => Err(anyhow!("the entry holds no statement")),
    }
}

fn hash_of(id: &str) -> Result<[u8; 32]> {
    let mut hash = [0u8; 32];
    hex::decode_to_slice(id, &mut hash).with_context(|| format!("'{id}' is not an id"))?;
    Ok(hash)
}
