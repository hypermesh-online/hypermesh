// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! How much of its disk a node lends to its peers, and to which of them.

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hypermesh_lib::ids::node_ids;
use hypermesh_lib::Period;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::fair_share::share_of;
use crate::os_integration::{create_os_abstraction, OsAbstraction, StorageInfo};

/// Lent storage never takes the last 5 % of a disk, or the last 10 GB of a large one.
const KEPT_FREE_PERCENT: u64 = 5;
const KEPT_FREE_AT_MOST: u64 = 10_000_000_000;

/// `[lend]` in the node's configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LendConfig {
    /// A share of the disk that holds the node's data ("10%"), or a size ("50GB"). "0" lends nothing.
    pub storage: Amount,
    /// The ids of the nodes that may store here. None named: every peer of the network.
    #[serde(deserialize_with = "node_ids")]
    pub peers: Vec<String>,
    /// How long a shard is kept for a peer that no longer asks for it to be kept.
    pub keep: Period,
}

impl Default for LendConfig {
    fn default() -> Self {
        Self {
            storage: Amount::default(),
            peers: Vec::new(),
            keep: Period::hours(30 * 24),
        }
    }
}

/// How much a node lends.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Written", into = "String")]
pub enum Amount {
    Percent(f64),
    Bytes(u64),
}

impl Default for Amount {
    fn default() -> Self {
        Self::Percent(10.0)
    }
}

/// An amount as people write it.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    Bytes(u64),
    Text(String),
}

const UNITS: [(&str, u64); 5] = [
    ("TB", 1_000_000_000_000),
    ("GB", 1_000_000_000),
    ("MB", 1_000_000),
    ("KB", 1_000),
    ("B", 1),
];

impl TryFrom<Written> for Amount {
    type Error = String;

    fn try_from(written: Written) -> Result<Self, String> {
        let text = match written {
            Written::Bytes(bytes) => return Ok(Self::Bytes(bytes)),
            Written::Text(text) => text,
        };
        let number = |digits: &str| {
            let number = digits.trim().parse::<f64>().ok();
            number.filter(|n| n.is_finite() && *n >= 0.0)
        };
        let upper = text.trim().to_uppercase();
        let amount = if let Some(share) = upper.strip_suffix('%') {
            number(share).filter(|n| *n <= 100.0).map(Self::Percent)
        } else {
            let unit = UNITS
                .iter()
                .find_map(|(unit, bytes)| Some((upper.strip_suffix(unit)?, *bytes)));
            let (digits, bytes) = unit.unwrap_or((&upper, 1));
            number(digits).map(|n| Self::Bytes((n * bytes as f64) as u64))
        };
        amount.ok_or_else(|| {
            format!(
                "'{text}' is neither a share up to 100%, like \"10%\", nor a size, like \"50GB\""
            )
        })
    }
}

impl From<Amount> for String {
    fn from(amount: Amount) -> Self {
        amount.to_string()
    }
}

impl fmt::Display for Amount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Percent(share) => write!(f, "{share}%"),
            Self::Bytes(0) => write!(f, "0"),
            Self::Bytes(bytes) => {
                let whole = UNITS.iter().find(|(_, size)| bytes % size == 0);
                let (unit, size) = whole.unwrap_or(&("B", 1));
                write!(f, "{}{unit}", bytes / size)
            }
        }
    }
}

/// Why a node does not keep a shard for a peer. The peer is told no figures: how full a disk is, is
/// nobody else's business.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("this node stores no shards for you")]
    NotForYou,
    #[error("this node lends no more storage")]
    Full,
    #[error("this node lends no more storage to you, so that there is some for others")]
    YourShare,
    #[error("this node could not write the shard")]
    NotWritten,
}

/// What a node lends, worked out for the disk its data is on.
pub struct Lending {
    limit: u64,
    pub(super) keep: Duration,
    /// `None`: to every peer of the network.
    peers: Option<HashSet<String>>,
    /// The most one peer may have.
    each: u64,
    /// The folder the shards are in, and what tells how full its disk is.
    disk: Option<(PathBuf, Box<dyn OsAbstraction>)>,
}

impl Lending {
    /// Lend up to `limit` bytes to everybody, without a look at any disk.
    pub fn up_to(limit: u64) -> Self {
        Self {
            limit,
            keep: LendConfig::default().keep.into(),
            peers: None,
            each: limit,
            disk: None,
        }
    }

    /// The same, on a network that anybody may join: unless its peers are named, nobody gets more
    /// than their share.
    pub fn to_strangers(self) -> Self {
        let each = match self.peers {
            Some(_) => self.limit,
            None => share_of(self.limit),
        };
        Self { each, ..self }
    }

    /// Lend as configured, of the disk that `folder` is on.
    pub fn new(config: &LendConfig, folder: &Path) -> Self {
        let disk = create_os_abstraction()
            .ok()
            .map(|os| (folder.to_path_buf(), os));
        let total = disk.as_ref().and_then(storage).map(|disk| disk.total_bytes);
        let limit = match (config.storage, total) {
            (Amount::Bytes(bytes), _) => bytes,
            (Amount::Percent(share), Some(total)) => (total as f64 * share / 100.0) as u64,
            (Amount::Percent(share), None) => {
                warn!(
                    "Lending nothing: {share}% of the disk is unknown, because its size is. \
                     Set lend.storage to a size, like \"50GB\""
                );
                0
            }
        };
        let named = config.peers.len();
        let whom = match named {
            0 => "every peer of the network".to_string(),
            _ => format!("{named} named peers"),
        };
        info!(
            "Lending {} ({} MB) of the disk to {whom} (lend.storage, lend.peers)",
            config.storage,
            limit / 1_000_000
        );
        Self {
            limit,
            keep: config.keep.into(),
            peers: (named > 0).then(|| config.peers.iter().cloned().collect()),
            each: limit,
            disk,
        }
    }

    pub fn limit(&self) -> u64 {
        self.limit
    }

    /// Whether `bytes` more may be kept for `peer`, with `lent` bytes lent already, `theirs` of them
    /// to this peer.
    pub(super) fn grants(
        &self,
        peer: &str,
        lent: u64,
        theirs: u64,
        bytes: u64,
    ) -> Result<(), Refusal> {
        if self
            .peers
            .as_ref()
            .is_some_and(|peers| !peers.contains(peer))
        {
            return Err(Refusal::NotForYou);
        }
        if !self.has_room(lent, bytes) {
            return Err(Refusal::Full);
        }
        if bytes > 0 && theirs.saturating_add(bytes) > self.each {
            return Err(Refusal::YourShare);
        }
        Ok(())
    }

    /// Whether `bytes` more may be kept for others at all.
    pub(super) fn has_room(&self, lent: u64, bytes: u64) -> bool {
        if bytes == 0 {
            return true; // It is here anyway.
        }
        bytes <= self.room(lent)
    }

    /// How many bytes more may be kept for others, with `lent` bytes lent already.
    pub(super) fn room(&self, lent: u64) -> u64 {
        let promised = self.limit.saturating_sub(lent);
        let Some(disk) = self.disk.as_ref().and_then(storage) else {
            return promised;
        };
        let kept_free = (disk.total_bytes / 100 * KEPT_FREE_PERCENT).min(KEPT_FREE_AT_MOST);
        promised.min(disk.available_bytes.saturating_sub(kept_free))
    }
}

fn storage((folder, os): &(PathBuf, Box<dyn OsAbstraction>)) -> Option<StorageInfo> {
    os.storage_of(folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::shard_store::ShardStore;
    use hypermesh_lib::ContentHash;

    fn read(text: &str) -> Result<LendConfig, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }

    #[test]
    fn amounts_are_read_and_written_as_people_write_them() {
        for (written, meant, back) in [
            ("\"10%\"", Amount::Percent(10.0), "10%"),
            ("\"100 %\"", Amount::Percent(100.0), "100%"),
            ("\"0.5%\"", Amount::Percent(0.5), "0.5%"),
            ("\"50GB\"", Amount::Bytes(50_000_000_000), "50GB"),
            ("\"1.5 gb\"", Amount::Bytes(1_500_000_000), "1500MB"),
            ("\"0\"", Amount::Bytes(0), "0"),
            ("0", Amount::Bytes(0), "0"),
            ("1234", Amount::Bytes(1234), "1234B"),
        ] {
            let config = read(&format!("storage = {written}")).expect("test: an amount");
            assert_eq!(config.storage, meant, "{written}");
            assert_eq!(config.storage.to_string(), back, "{written}");
        }
        for wrong in [
            "\"101%\"",
            "\"-1%\"",
            "\"lots\"",
            "\"\"",
            "\"NaN%\"",
            "\"5 apples\"",
            "-1",
        ] {
            assert!(read(&format!("storage = {wrong}")).is_err(), "{wrong}");
        }
        assert_eq!(read("").expect("test: nothing said"), LendConfig::default());
        assert!(read("peers = [\"bob\"]").is_err());
    }

    #[test]
    fn a_node_lends_to_whom_it_names_and_no_more_than_it_said() {
        let friend = "ab".repeat(32);
        let config = LendConfig {
            storage: Amount::Bytes(100),
            peers: vec![friend.clone()],
            ..LendConfig::default()
        };
        let lending = Lending::new(&config, Path::new("/nonexistent"));
        assert_eq!(lending.grants(&friend, 40, 40, 60), Ok(()));
        assert_eq!(lending.grants(&friend, 41, 0, 60), Err(Refusal::Full));
        assert_eq!(lending.grants(&friend, u64::MAX, 0, 60), Err(Refusal::Full));
        assert_eq!(lending.grants("cd", 0, 0, 1), Err(Refusal::NotForYou));
        assert_eq!((lending.room(40), lending.room(500)), (60, 0));
        assert!(
            lending.has_room(500, 0),
            "what is here anyway takes nothing"
        );
    }

    #[test]
    fn where_anybody_may_join_one_gets_an_eighth_unless_it_is_named() {
        let open = Lending::up_to(800).to_strangers();
        assert_eq!(open.grants("a", 90, 90, 10), Ok(()));
        assert_eq!(open.grants("a", 100, 100, 1), Err(Refusal::YourShare));
        assert_eq!(open.grants("a", 100, 100, 0), Ok(()), "it is here anyway");
        assert_eq!(open.grants("b", 100, 0, 100), Ok(()));

        let friend = "ab".repeat(32);
        let config = LendConfig {
            storage: Amount::Bytes(800),
            peers: vec![friend.clone()],
            ..LendConfig::default()
        };
        let named = Lending::new(&config, Path::new("/nonexistent")).to_strangers();
        assert_eq!(named.grants(&friend, 100, 100, 700), Ok(()));
    }

    // What the store makes of it.

    fn shard(seed: u8) -> (ContentHash, Vec<u8>) {
        let data = vec![seed; 4000];
        (ContentHash(*blake3::hash(&data).as_bytes()), data)
    }

    /// Room for two shards of up to 4096 bytes, with their records.
    fn lends_two(dir: &std::path::Path) -> ShardStore {
        ShardStore::new_with_dir(dir.to_path_buf()).lending(Lending::up_to(2 * 3 * 4096))
    }

    #[tokio::test]
    async fn peers_get_what_is_lent_and_the_node_what_it_needs() {
        let dir = tempfile::tempdir().expect("test: folder");
        let store = lends_two(dir.path());
        let [(a, data_a), (b, data_b), (c, data_c)] = [shard(1), shard(2), shard(3)];
        assert_eq!(store.store_for_peer(a, &data_a, "p"), Ok(()));
        assert_eq!(
            store.store_for_peer(a, &data_a, "q"),
            Ok(()),
            "costs nothing twice"
        );
        assert_eq!(store.store_for_peer(b, &data_b, "p"), Ok(()));
        assert_eq!(store.store_for_peer(c, &data_c, "p"), Err(Refusal::Full));
        assert!(!store.has(&c).await);
        assert!(
            !store.claim_mirror(c, &data_c),
            "a mirror is lent storage too"
        );

        store.store(c, data_c.clone()).await;
        assert_eq!(store.get(&c).await, Some(data_c.clone()));
        assert_eq!(
            store.lent(),
            (24_576, 24_576),
            "its own takes nothing of it"
        );
        assert_eq!(
            store.store_for_peer(c, &data_c, "p"),
            Ok(()),
            "it is here anyway"
        );

        // Once the node needs a shard itself, it is no longer lent.
        store.store(a, data_a).await;
        assert_eq!(store.lent().0, 12_288);
        // And one it no longer needs stays for the peer.
        store.remove(&c).await;
        assert_eq!(store.get(&c).await, Some(data_c));
        assert_eq!(store.lent().0, 24_576);
    }

    #[tokio::test]
    async fn a_strangers_share_comes_back_when_it_wants_a_shard_no_longer() {
        let dir = tempfile::tempdir().expect("test: folder");
        // An eighth is one shard with its record.
        let open = || {
            let lending = Lending::up_to(8 * 3 * 4096).to_strangers();
            ShardStore::new_with_dir(dir.path().to_path_buf()).lending(lending)
        };
        let [(a, data_a), (b, data_b)] = [shard(1), shard(2)];
        let store = open();
        assert_eq!(store.store_for_peer(a, &data_a, "p"), Ok(()));
        assert_eq!(
            store.store_for_peer(b, &data_b, "p"),
            Err(Refusal::YourShare)
        );
        assert_eq!(store.store_for_peer(b, &data_b, "q"), Ok(()));
        drop(store);

        let store = open();
        let (c, data_c) = shard(3);
        let refused = store.store_for_peer(c, &data_c, "p");
        assert_eq!(refused, Err(Refusal::YourShare), "after a restart too");
        store.end_loans_of("p", &[a]);
        assert_eq!(store.store_for_peer(c, &data_c, "p"), Ok(()));
        // What the node holds for itself as well is no longer on anybody's account.
        store.store(c, data_c).await;
        assert_eq!(store.store_for_peer(a, &data_a, "p"), Ok(()));
    }

    #[tokio::test]
    async fn a_restart_forgets_neither_the_peers_nor_the_limit() {
        let dir = tempfile::tempdir().expect("test: folder");
        let [(a, data_a), (b, data_b), (c, data_c)] = [shard(1), shard(2), shard(3)];
        let store = lends_two(dir.path());
        store.store_for_peer(a, &data_a, "p").expect("test: room");
        store.store_for_peer(b, &data_b, "p").expect("test: room");
        drop(store);

        let store = lends_two(dir.path());
        assert_eq!(store.lent().0, 24_576);
        assert_eq!(store.store_for_peer(c, &data_c, "p"), Err(Refusal::Full));
        assert_eq!(store.get(&a).await, Some(data_a));

        let lends_nothing = ShardStore::new_with_dir(dir.path().to_path_buf());
        assert_eq!(
            lends_nothing.store_for_peer(c, &data_c, "p"),
            Err(Refusal::Full)
        );
        assert_eq!(
            lends_nothing.get(&b).await,
            Some(data_b),
            "what it took it keeps"
        );
    }

    #[tokio::test]
    async fn a_shard_that_cannot_be_written_is_refused_and_not_counted() {
        let dir = tempfile::tempdir().expect("test: folder");
        let blocked = dir.path().join("not-a-directory");
        std::fs::write(&blocked, b"file").expect("test: a file in the way");
        let store = ShardStore::new_with_dir(blocked).lending(Lending::up_to(u64::MAX));
        let (a, data) = shard(1);
        assert_eq!(
            store.store_for_peer(a, &data, "p"),
            Err(Refusal::NotWritten)
        );
        assert!(!store.has(&a).await);
        assert_eq!(store.lent().0, 0);
    }
}
