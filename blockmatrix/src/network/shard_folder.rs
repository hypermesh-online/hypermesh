// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The folder a node keeps shards in: `<hash>` is a shard, `<hash>.ref` how often the node itself
//! holds it, and `<hash>.for` the peers it is kept for, with the time each last asked for that.

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use hypermesh_lib::ContentHash;
use tracing::warn;

/// Disks give out space in blocks; most use this size.
const BLOCK: u64 = 4096;

/// What a shard of `length` bytes takes on disk, with its two records.
pub(super) fn bytes_on_disk(length: u64) -> u64 {
    length
        .max(1)
        .div_ceil(BLOCK)
        .saturating_add(2)
        .saturating_mul(BLOCK)
}

/// The peers a shard is kept for, and when each last asked for that, in seconds since 1970.
pub(super) type Loans = BTreeMap<String, u64>;

pub(super) fn now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |time| time.as_secs())
}

fn loan(line: &str) -> (String, u64) {
    let (peer, asked) = line.split_once(' ').unwrap_or((line, ""));
    (peer.to_string(), asked.parse().unwrap_or_else(|_| now()))
}

/// A shard found in the folder.
pub(super) struct Found {
    pub(super) id: ContentHash,
    pub(super) length: u64,
    pub(super) ref_count: u32,
    pub(super) lent_to: Loans,
}

pub(super) struct ShardFolder(PathBuf);

impl ShardFolder {
    pub(super) fn open(path: PathBuf) -> Self {
        if let Err(e) = std::fs::create_dir_all(&path) {
            warn!("Failed to create shard directory {}: {e}", path.display());
        }
        Self(path)
    }

    /// The shards in the folder. What a crash left half done is removed.
    pub(super) fn shards(&self) -> Vec<Found> {
        let entries = match std::fs::read_dir(&self.0) {
            Ok(entries) => entries,
            Err(e) => {
                warn!("Failed to read shard directory {}: {e}", self.0.display());
                return Vec::new();
            }
        };
        let names: HashSet<String> = entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        for name in &names {
            let whole = name.ends_with(".part");
            let alone = name.strip_suffix(".ref").or(name.strip_suffix(".for"));
            if whole || alone.is_some_and(|shard| !names.contains(shard)) {
                let _ = std::fs::remove_file(self.0.join(name));
            }
        }
        names.iter().filter_map(|name| self.found(name)).collect()
    }

    fn found(&self, name: &str) -> Option<Found> {
        let mut id = [0u8; 32];
        hex::decode_to_slice(name, &mut id).ok()?;
        let length = std::fs::metadata(self.0.join(name)).ok()?.len();
        let lent_to = std::fs::read_to_string(self.0.join(format!("{name}.for")));
        let lent_to: Loans = lent_to
            .map(|peers| peers.lines().map(loan).collect())
            .unwrap_or_default();
        let counted = std::fs::read(self.0.join(format!("{name}.ref"))).ok();
        let counted = counted.and_then(|bytes| Some(u32::from_le_bytes(bytes.try_into().ok()?)));
        // Without any record it is the node's own.
        let ref_count = counted.unwrap_or(u32::from(lent_to.is_empty()));
        Some(Found {
            id: ContentHash(id),
            length,
            ref_count,
            lent_to,
        })
    }

    fn path(&self, id: &ContentHash) -> PathBuf {
        self.0.join(hex::encode(id.0))
    }

    pub(super) fn length(&self, id: &ContentHash) -> Option<u64> {
        let file = std::fs::metadata(self.path(id)).ok()?;
        Some(file.len())
    }

    pub(super) fn read(&self, id: &ContentHash) -> io::Result<Vec<u8>> {
        std::fs::read(self.path(id))
    }

    /// Write a shard. A crash leaves all of it or nothing.
    pub(super) fn write(&self, id: &ContentHash, data: &[u8]) -> io::Result<()> {
        let path = self.path(id);
        let part = path.with_extension("part");
        std::fs::write(&part, data)
            .and_then(|()| std::fs::rename(&part, &path))
            .inspect_err(|_| drop(std::fs::remove_file(&part)))
    }

    /// Write down who holds a shard. Before the shard itself, so that a crash cannot leave a peer's
    /// shard behind as the node's own.
    pub(super) fn record(
        &self,
        id: &ContentHash,
        ref_count: u32,
        lent_to: &Loans,
    ) -> io::Result<()> {
        let path = self.path(id);
        let peers = path.with_extension("for");
        if lent_to.is_empty() {
            remove(&peers);
        } else {
            let lines = lent_to
                .iter()
                .map(|(peer, asked)| format!("{peer} {asked}"));
            std::fs::write(peers, lines.collect::<Vec<_>>().join("\n"))?;
        }
        std::fs::write(path.with_extension("ref"), ref_count.to_le_bytes())
    }

    pub(super) fn remove(&self, id: &ContentHash) {
        let path = self.path(id);
        remove(&path);
        remove(&path.with_extension("ref"));
        remove(&path.with_extension("for"));
    }
}

fn remove(path: &Path) {
    if let Err(e) = std::fs::remove_file(path) {
        if e.kind() != io::ErrorKind::NotFound {
            warn!("Failed to remove {}: {e}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shard_comes_back_with_who_holds_it_and_leftovers_go() {
        let dir = tempfile::tempdir().expect("test: folder");
        let folder = ShardFolder::open(dir.path().to_path_buf());
        let (own, lent, old) = (
            ContentHash([1; 32]),
            ContentHash([2; 32]),
            ContentHash([3; 32]),
        );
        let peers = Loans::from([("ab".repeat(32), 7), ("cd".repeat(32), 8)]);
        folder.record(&own, 2, &Loans::new()).expect("test: record");
        folder.write(&own, b"mine").expect("test: write");
        folder.record(&lent, 0, &peers).expect("test: record");
        folder.write(&lent, b"theirs").expect("test: write");
        folder
            .write(&old, b"without a record")
            .expect("test: write");
        // A crash between the record and the shard, and one within a shard.
        folder
            .record(&ContentHash([4; 32]), 0, &peers)
            .expect("test: record");
        std::fs::write(dir.path().join("half.part"), b"ha").expect("test: write");

        let mut found = folder.shards();
        found.sort_by_key(|shard| shard.id.0);
        let held: Vec<_> = found
            .iter()
            .map(|f| (f.length, f.ref_count, f.lent_to.len()))
            .collect();
        assert_eq!(held, [(4, 2, 0), (6, 0, 2), (16, 1, 0)]);
        assert_eq!(found[1].lent_to, peers, "with the time each last asked");
        assert_eq!(folder.read(&lent).expect("test: read"), b"theirs");
        for id in [own, lent, old] {
            folder.remove(&id);
        }
        assert_eq!(
            std::fs::read_dir(dir.path()).expect("test: list").count(),
            0
        );
    }
}
