// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Hands out the keys of this node's assets, and fetches those of others'.

use anyhow::{anyhow, bail, ensure, Result};
use std::future::Future;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tracing::info;

use super::grants::{Grant, Grants};
use super::key_custody::KeyCustody;
use super::key_exchange::{Handed, KeyGrant, KeyReply, KeyRequest, PendingKey};
use super::lent_keys::LentKeys;
use super::shard_files::ShardFiles;
use super::shard_holders::ShardHolders;
use super::shard_map::ShardMap;
use crate::assets::pipeline::DecryptionKey;
use crate::blockchain::PresentedAssetChain;
use crate::network::receipt::for_others;
use hypermesh_lib::Why;

/// How often expired keys are looked for.
const EXPIRY_INTERVAL: Duration = Duration::from_secs(5);

/// An owner's answer, and the FALCON key the owner proved when it connected.
pub struct Answer {
    pub reply: KeyReply,
    pub owner_pubkey: Vec<u8>,
}

pub struct KeyDesk {
    keys: KeyCustody,
    maps: ShardFiles,
    holders: ShardHolders,
    grants: Grants,
    lent: LentKeys,
}

impl KeyDesk {
    pub fn new(data_dir: &Path, node_id: &str) -> Self {
        Self {
            keys: KeyCustody::new(data_dir, node_id),
            maps: ShardFiles::in_data_dir(data_dir),
            holders: ShardHolders::in_data_dir(data_dir),
            grants: Grants::in_data_dir(data_dir),
            lent: LentKeys::in_data_dir(data_dir),
        }
    }

    /// Let `node` have the key to one of our assets, `valid_secs` at a time.
    pub fn allow(&self, asset_id: &str, node: &str, valid_secs: u64) -> Result<()> {
        self.grants.allow(asset_id, node, valid_secs)
    }

    /// Stop handing `node` the key. Returns whether it could have it before.
    pub fn revoke(&self, asset_id: &str, node: &str) -> Result<bool> {
        self.grants.revoke(asset_id, node)
    }

    /// Who may have the key to `asset_id`, or to any of our assets.
    pub fn grants(&self, asset_id: Option<&str>) -> Result<Vec<Grant>> {
        self.grants.list(asset_id)
    }

    /// Answer `peer`, which proved to hold `peer_pubkey` when it connected. If it may have the
    /// key, it gets the asset's `record` too.
    pub fn answer(
        &self,
        request: &KeyRequest,
        record: Option<PresentedAssetChain>,
        peer: &str,
        peer_pubkey: &[u8],
    ) -> KeyReply {
        match self.grant(request, record, peer, peer_pubkey) {
            Ok(grant) => {
                info!("Handed {peer} the key to asset {}", request.asset_id);
                KeyReply::Granted(grant)
            }
            Err(e) => {
                info!(
                    "Refused {peer} the key to asset {}: {e:#}",
                    request.asset_id
                );
                KeyReply::Refused(for_others(&e, e.to_string()))
            }
        }
    }

    fn grant(
        &self,
        request: &KeyRequest,
        record: Option<PresentedAssetChain>,
        peer: &str,
        peer_pubkey: &[u8],
    ) -> Result<KeyGrant> {
        ensure!(request.recipient == peer, "a node can only ask for itself");
        // The same answer for an asset that does not exist: which ones do is
        // not the asker's business.
        let valid_secs = self
            .grants
            .valid_secs(&request.asset_id, peer)
            .ok_or_else(|| anyhow!("the asset is not shared with this node"))?;
        let us = self.keys.identity()?;
        ensure!(request.owner == us.node_id, "it is meant for another node");
        ensure!(
            request.is_signed_by(peer_pubkey),
            "the request's signature is not the asker's"
        );
        let map = self.maps.load_map(&request.asset_id)?;
        let Some(envelope) = &map.key_envelope else {
            bail!("the asset has no key");
        };
        let kept = self.holders.load(&request.asset_id)?;
        let kept = kept.into_iter().flat_map(|kept| kept.shards);
        let handed = Handed {
            key: self.keys.open(envelope)?,
            record,
            kept_by: kept.map(|shard| shard.holder).collect(),
        };
        KeyGrant::issue(&us, request, &handed, valid_secs)
    }

    /// The key to the asset `map` describes, or `None` if it needs none.
    ///
    /// For another node's asset this is the key it lent us; when that one has
    /// expired, a new one is [borrowed](Self::borrow).
    pub async fn key_for<F, Fut>(&self, map: &ShardMap, ask: F) -> Result<Option<DecryptionKey>>
    where
        F: FnOnce(KeyRequest) -> Fut,
        Fut: Future<Output = Result<Answer>>,
    {
        if let Some(ours) = &map.key_envelope {
            return self.keys.open(ours).map(Some);
        }
        let Some(owner) = &map.key_owner else {
            return Ok(None);
        };
        if let Some(lent) = self.lent.get(&map.asset_id, now()) {
            return self.keys.open(&lent).map(Some);
        }
        let handed = self.borrow(owner, &map.asset_id, ask).await?;
        let kept_by = handed.kept_by;
        self.maps.save_map(&ShardMap {
            kept_by,
            ..map.clone()
        })?;
        Ok(Some(handed.key))
    }

    /// Ask `owner` for the key to its asset, and keep it for as long as it is
    /// valid. `ask` carries the request to the owner.
    pub async fn borrow<F, Fut>(&self, owner: &str, asset_id: &str, ask: F) -> Result<Handed>
    where
        F: FnOnce(KeyRequest) -> Fut,
        Fut: Future<Output = Result<Answer>>,
    {
        let pending = PendingKey::create(&self.keys.identity()?, owner, asset_id)?;
        let answer = ask(pending.request().clone())
            .await
            .map_err(|e| anyhow!("could not ask {owner} for the key to asset {asset_id}: {e:#}"))?;
        let grant = match answer.reply {
            KeyReply::Granted(grant) => grant,
            KeyReply::Refused(why) => {
                let said = format!("{owner} refused the key to asset {asset_id}: {why}");
                return Err(Why::Refused.says(said));
            }
        };
        let handed = pending.open(&grant, &answer.owner_pubkey)?;
        let expires_at = now().saturating_add(grant.valid_secs);
        let key = self.keys.seal(&handed.key)?;
        self.lent.put(asset_id, key, expires_at)?;
        Ok(handed)
    }

    /// Delete lent keys as they expire, until the node stops.
    pub async fn expire_keys(&self) {
        let mut interval = tokio::time::interval(EXPIRY_INTERVAL);
        loop {
            interval.tick().await;
            self.lent.expire(now());
        }
    }
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

#[cfg(test)]
#[path = "tests/key_desk.rs"]
mod tests;
