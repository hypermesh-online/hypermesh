// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Keeps the shards of this node's assets with peers.
//!
//! A node that stores an asset for the network gives each shard to a peer. From then on it asks
//! the peers whether they still have them, and gives those of a peer that lost them, or is gone,
//! to another. The owner alone does this, for its own assets: it has every shard, and nobody has
//! to agree with it. A peer keeps a shard until the owner says it need not, or has not asked for
//! it for `lend.keep`.

mod absence;
mod question;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use hypermesh_lib::PrivacyMode;
use rand::seq::index::sample;
use tokio::time::MissedTickBehavior;
use tracing::{debug, info, warn};

pub(crate) use question::{handle_shard_question, ShardQuestion, SHARD_QUESTION_TAG};

use self::absence::Absences;
use self::question::{proof, Errand, PROOFS, SHARDS};
use super::placement::{place_shards, Held};
use super::shard_distribution::distribute_to_peers;
use super::shard_store::ShardStore;
use super::shard_transport::ShardTransport;
use super::{NetworkManager, NetworkNode};
use crate::assets::core::NetworkScope;
use crate::assets::pipeline::sharding::{Shard, ShardMetadata};
use crate::blockchain::block::StoragePointer;
use crate::blockchain::present::{author, Presents};
use crate::blockchain::NodeBlockchain;
use crate::sharing::shard_files::ShardFiles;
use crate::sharing::shard_holders::{Holders, ShardHolders};

/// How long a peer may take to answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(30);
/// How long one round may give shards away. The rest is for the next one.
const GIVING: Duration = Duration::from_secs(60);
/// A node that has just started waits for its peers to say what they want kept.
const TIME_TO_ASK: Duration = Duration::from_secs(2 * 3_600);

/// A shard of an asset, by its place in the asset's record.
type Place = (String, usize);

pub struct ShardKeeper {
    network: Arc<NetworkManager>,
    transport: Arc<dyn ShardTransport>,
    store: Arc<ShardStore>,
    blockchain: Arc<NodeBlockchain>,
    files: ShardFiles,
    records: ShardHolders,
    /// What the records say.
    assets: BTreeMap<String, Holders>,
    gone_after: Duration,
    absences: Absences,
    /// When each peer last answered.
    answered: HashMap<String, Instant>,
    /// Peers that took no shard or lost one get none until then.
    spared: HashMap<String, Instant>,
    started: Instant,
    last_round: Instant,
}

impl ShardKeeper {
    pub fn new(
        network: Arc<NetworkManager>,
        transport: Arc<dyn ShardTransport>,
        store: Arc<ShardStore>,
        blockchain: Arc<NodeBlockchain>,
        data_dir: &Path,
        gone_after: Duration,
    ) -> Self {
        Self {
            network,
            transport,
            store,
            blockchain,
            files: ShardFiles::in_data_dir(data_dir),
            records: ShardHolders::in_data_dir(data_dir),
            assets: BTreeMap::new(),
            gone_after,
            absences: Absences::in_data_dir(data_dir),
            answered: HashMap::new(),
            spared: HashMap::new(),
            started: Instant::now(),
            last_round: Instant::now(),
        }
    }

    /// Often enough to notice in time that a peer is gone.
    fn between_questions(&self) -> Duration {
        (self.gone_after / 4).clamp(Duration::from_secs(1), Duration::from_secs(3_600))
    }

    /// Work until the node stops.
    pub async fn run(mut self) {
        self.adopt().await;
        let shortest = self.gone_after.min(self.store.keeps_for());
        let pause = (shortest / 8).clamp(Duration::from_secs(1), Duration::from_secs(60));
        let mut interval = tokio::time::interval(pause);
        interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            self.end_loans();
            // An anonymous node does not tell its peers what is its own.
            if !self.network.is_anonymous().await {
                self.round().await;
            }
        }
    }

    fn end_loans(&self) {
        if self.started.elapsed() < TIME_TO_ASK.min(self.store.keeps_for()) {
            return;
        }
        let ended = self.store.end_forgotten_loans();
        if ended > 0 {
            info!("{ended} shards were kept for peers that no longer ask for it (lend.keep)");
        }
    }

    /// Start a record for assets of this node's that have none: the node stopped before it was
    /// written.
    async fn adopt(&self) {
        let recorded: HashSet<String> = self.records.assets().into_iter().collect();
        for (hash, _) in self.blockchain.asset_heads(Presents::Own).await {
            let asset = hex::encode(hash);
            if recorded.contains(&asset) || !self.files.has_map(&asset) {
                continue;
            }
            let Some(head) = self.blockchain.asset_head(&hash).await else {
                continue;
            };
            let Some(entry) = self.blockchain.entry_at(&head).await else {
                continue;
            };
            let StoragePointer::Sharded { shard_hashes, .. } = &entry.storage_pointer else {
                continue;
            };
            if author(&entry) != self.network.get_node_id() {
                continue;
            }
            let private = entry.registration.network_scope != NetworkScope::Global;
            let hashes: Vec<String> = shard_hashes.iter().map(hex::encode).collect();
            self.save(&asset, &Holders::nobody(private, &hashes));
        }
    }

    async fn round(&mut self) {
        self.read_new_records();
        let linked: Vec<_> = self.network.linked_peers().await;
        let present = self.ask_all(&linked).await;
        self.note_absences(&present);
        self.leave_the_gone();
        let peers = linked.into_iter().map(|(node, _)| node);
        let peers = peers.filter(|node| present.contains(&node.node_id));
        self.give(peers.collect()).await;
    }

    fn read_new_records(&mut self) {
        for asset in self.records.assets() {
            if self.assets.contains_key(&asset) {
                continue;
            }
            match self.records.load(&asset) {
                Ok(Some(holders)) => drop(self.assets.insert(asset, holders)),
                Ok(None) => {}
                Err(e) => warn!("Who keeps the shards of {asset} is unknown: {e:#}"),
            }
        }
    }

    fn save(&self, asset: &str, holders: &Holders) {
        if let Err(e) = self.records.save(asset, holders) {
            warn!("Who keeps the shards of {asset} is not saved: {e:#}");
        }
    }

    /// Ask every peer that keeps shards and was not asked lately. Returns those that are there.
    async fn ask_all(
        &mut self,
        linked: &[(NetworkNode, Arc<stoq::Connection>)],
    ) -> HashSet<String> {
        let mut present = HashSet::new();
        let mut questions = Vec::new();
        for (node, connection) in linked {
            let peer = &node.node_id;
            let lately = self.answered.get(peer).map(Instant::elapsed);
            let lately = lately.is_some_and(|ago| ago < self.between_questions());
            let entrusted = self.entrusted_to(peer);
            if lately || entrusted.is_empty() {
                present.insert(peer.clone());
            } else {
                questions.push(self.ask(peer.clone(), connection, entrusted));
            }
        }
        for (peer, answer) in futures::future::join_all(questions).await {
            match answer {
                Ok(told) => {
                    self.apply(&peer, told);
                    self.answered.insert(peer.clone(), Instant::now());
                    present.insert(peer);
                }
                Err(e) => debug!("Peer {peer} does not say what it keeps: {e:#}"),
            }
        }
        present
    }

    fn entrusted_to(&self, peer: &str) -> Entrusted {
        let mut entrusted = Entrusted::default();
        let mut former = Vec::new();
        for (asset, holders) in &self.assets {
            for (index, shard) in holders.shards.iter().enumerate() {
                let Some(hash) = decoded(&shard.hash) else {
                    continue;
                };
                if shard.holder.as_deref() == Some(peer) {
                    entrusted.kept.push((hash, (asset.clone(), index)));
                } else if shard.former.contains(peer) {
                    former.push((hash, (asset.clone(), index)));
                }
            }
        }
        // Another asset may have the same shard there.
        let kept: HashSet<_> = entrusted.kept.iter().map(|(hash, _)| *hash).collect();
        former.retain(|(hash, _)| !kept.contains(hash));
        entrusted.former = former;
        entrusted
    }

    /// Ask one peer about all that was entrusted to it.
    async fn ask(
        &self,
        peer: String,
        connection: &stoq::Connection,
        entrusted: Entrusted,
    ) -> (String, anyhow::Result<Told>) {
        let mut told = Told::default();
        for part in entrusted.former.chunks(SHARDS) {
            let errand = Errand {
                release: part.iter().map(|(hash, _)| *hash).collect(),
                ..Errand::default()
            };
            let question = ShardQuestion::Kept(errand);
            if let Err(e) = question.put_to(connection, ANSWER_WITHIN).await {
                return (peer, Err(e));
            }
            told.released
                .extend(part.iter().map(|(_, place)| place.clone()));
        }
        for part in entrusted.kept.chunks(SHARDS) {
            match self.lost_of(connection, part).await {
                Ok(lost) => told.lost.extend(lost),
                Err(e) => return (peer, Err(e)),
            }
        }
        (peer, Ok(told))
    }

    /// Which of `kept` the peer has lost. It has to prove a few that it says it has.
    async fn lost_of(
        &self,
        connection: &stoq::Connection,
        kept: &[([u8; 32], Place)],
    ) -> anyhow::Result<Vec<Place>> {
        let nonce: [u8; 32] = rand::random();
        let some = sample(&mut rand::thread_rng(), kept.len(), kept.len().min(PROOFS));
        let errand = Errand {
            keep: kept.iter().map(|(hash, _)| *hash).collect(),
            prove: some.iter().map(|place| place as u32).collect(),
            nonce,
            release: Vec::new(),
        };
        let question = ShardQuestion::Kept(errand);
        let mut answer = question.put_to(connection, ANSWER_WITHIN).await?;
        for (place, theirs) in some.iter().zip(answer.proofs) {
            let (hash, (asset, _)) = &kept[place];
            let ours = self.files.read_shard(asset, &hex::encode(hash));
            // Nothing can be said about a shard that this node itself has lost.
            if ours.is_some_and(|data| proof(&nonce, &data) != theirs) {
                answer.here[place] = false;
            }
        }
        let lost = kept.iter().zip(answer.here).filter(|(_, here)| !here);
        Ok(lost.map(|((_, place), _)| place.clone()).collect())
    }

    fn apply(&mut self, peer: &str, told: Told) {
        let mut changed = BTreeSet::new();
        for (asset, index) in told.released {
            if let Some(holders) = self.assets.get_mut(&asset) {
                holders.shards[index].former.remove(peer);
                changed.insert(asset);
            }
        }
        if !told.lost.is_empty() {
            info!("Peer {peer} has lost {} shards of ours", told.lost.len());
            self.spare(peer);
        }
        for (asset, index) in told.lost {
            if let Some(holders) = self.assets.get_mut(&asset) {
                holders.shards[index].holder = None;
                changed.insert(asset);
            }
        }
        for asset in changed {
            self.save(&asset, &self.assets[&asset]);
        }
    }

    fn spare(&mut self, peer: &str) {
        let until = Instant::now() + self.between_questions();
        self.spared.insert(peer.to_string(), until);
    }

    fn note_absences(&mut self, present: &HashSet<String>) {
        let passed = self.last_round.elapsed();
        self.last_round = Instant::now();
        if present.is_empty() {
            return; // Perhaps it is this node that is cut off.
        }
        let shards = self.assets.values().flat_map(|holders| &holders.shards);
        let holders: BTreeSet<&String> = shards.filter_map(|shard| shard.holder.as_ref()).collect();
        let is_present = |peer: &str| present.contains(peer);
        self.absences.note(passed, holders.into_iter(), is_present);
    }

    /// Count no longer on peers that are gone, or that the user disconnected from.
    fn leave_the_gone(&mut self) {
        let dropped = self.network.dropped_peers();
        let (absences, limit) = (&self.absences, self.gone_after);
        let gone = |peer: &str| {
            absences.reached(peer, limit) || dropped.iter().any(|dropped| dropped == peer)
        };
        let mut left = BTreeSet::new();
        let mut changed = Vec::new();
        for (asset, holders) in &mut self.assets {
            let mut moved = false;
            for shard in &mut holders.shards {
                if shard.holder.as_deref().is_some_and(gone) {
                    left.extend(shard.holder.clone());
                    shard.leave_holder();
                    moved = true;
                }
            }
            if moved {
                changed.push(asset.clone());
            }
        }
        for peer in left {
            info!("Peer {peer} is gone; what it kept goes to others");
        }
        for asset in changed {
            self.save(&asset, &self.assets[&asset]);
        }
    }

    /// Give the shards that no peer keeps to `peers`.
    async fn give(&mut self, mut peers: Vec<NetworkNode>) {
        let began = Instant::now();
        self.spared.retain(|_, until| *until > began);
        peers.retain(|peer| !self.spared.contains_key(&peer.node_id));
        let alone = |holders: &Holders| holders.shards.iter().any(|shard| shard.holder.is_none());
        let waiting = self.assets.iter().filter(|(_, holders)| alone(holders));
        let waiting: Vec<String> = waiting.map(|(asset, _)| asset.clone()).collect();
        for asset in waiting {
            if peers.is_empty() || began.elapsed() > GIVING {
                return;
            }
            for refused in self.give_asset(&asset, &peers).await {
                self.spare(&refused);
                peers.retain(|peer| peer.node_id != refused);
            }
        }
    }

    /// Give an asset's shards that no peer keeps to `peers`. Returns those that would not.
    async fn give_asset(&mut self, asset: &str, peers: &[NetworkNode]) -> Vec<String> {
        let Some(holders) = self.assets.get_mut(asset) else {
            return Vec::new();
        };
        let privacy = match holders.private {
            true => PrivacyMode::PRIVATE,
            false => PrivacyMode::PUBLIC,
        };
        let alone = holders.shards.iter().enumerate();
        let alone = alone.filter(|(_, shard)| shard.holder.is_none());
        let shards: Vec<Shard> = alone
            .filter_map(|(index, shard)| {
                let data = self.files.read_shard(asset, &shard.hash)?;
                let metadata = ShardMetadata {
                    index,
                    ..ShardMetadata::default()
                };
                Some(Shard { data, metadata })
            })
            .collect();
        let mut held = Held::new();
        for holder in holders
            .shards
            .iter()
            .filter_map(|shard| shard.holder.clone())
        {
            *held.entry(holder).or_default() += 1;
        }
        let placements = place_shards(peers, &shards, &held, asset, privacy).await;
        let transport = self.transport.as_ref();
        let given = distribute_to_peers(
            &shards,
            asset,
            privacy,
            placements,
            peers.to_vec(),
            &held,
            transport,
        );
        let given = given.await;
        for (index, (placement, kept)) in given.placed {
            if kept {
                holders.shards[index].given_to(&placement.node_id);
            }
        }
        if let Err(e) = self.records.save(asset, holders) {
            warn!("Who keeps the shards of {asset} is not saved: {e:#}");
        }
        given.reasons.into_keys().collect()
    }
}

/// What a peer was given.
#[derive(Default)]
struct Entrusted {
    kept: Vec<([u8; 32], Place)>,
    /// What it need not keep any more, but does not know yet.
    former: Vec<([u8; 32], Place)>,
}

impl Entrusted {
    fn is_empty(&self) -> bool {
        self.kept.is_empty() && self.former.is_empty()
    }
}

/// What a peer said about it.
#[derive(Default)]
struct Told {
    lost: Vec<Place>,
    released: Vec<Place>,
}

fn decoded(hash: &str) -> Option<[u8; 32]> {
    let mut id = [0u8; 32];
    hex::decode_to_slice(hash, &mut id).ok()?;
    Some(id)
}
