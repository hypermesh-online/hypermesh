// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! The Merkle tree of certificate logs: RFC 6962 section 2.1, checks as in RFC 9162 section 2.1.
//!
//! An inclusion path shows that an entry is in the log, a consistency proof that a log has only
//! grown since an earlier head. Neither needs the log's word for it.

use sha2::{Digest, Sha256};

pub type Hash = [u8; 32];

/// The hash of an entry.
pub fn leaf(entry: &[u8]) -> Hash {
    Sha256::new()
        .chain_update([0])
        .chain_update(entry)
        .finalize()
        .into()
}

fn node(left: &Hash, right: &Hash) -> Hash {
    let hasher = Sha256::new().chain_update([1]);
    hasher
        .chain_update(left)
        .chain_update(right)
        .finalize()
        .into()
}

/// The largest power of two below `size`, which is at least 2.
fn split(size: usize) -> usize {
    1 << (size - 1).ilog2()
}

pub fn root(leaves: &[Hash]) -> Hash {
    match leaves {
        [] => Sha256::digest([]).into(),
        [only] => *only,
        _ => {
            let (left, right) = leaves.split_at(split(leaves.len()));
            node(&root(left), &root(right))
        }
    }
}

/// The path from entry `index` to the root of all `leaves`.
pub fn inclusion(leaves: &[Hash], index: usize) -> Vec<Hash> {
    if leaves.len() < 2 {
        return Vec::new();
    }
    let half = split(leaves.len());
    let (left, right) = leaves.split_at(half);
    let (mut path, other) = if index < half {
        (inclusion(left, index), root(right))
    } else {
        (inclusion(right, index - half), root(left))
    };
    path.push(other);
    path
}

/// Shows that the first `old` of `leaves` are what a log of that size held.
pub fn consistency(leaves: &[Hash], old: usize) -> Vec<Hash> {
    if old == 0 || old >= leaves.len() {
        return Vec::new();
    }
    subproof(leaves, old, true)
}

fn subproof(leaves: &[Hash], old: usize, known: bool) -> Vec<Hash> {
    if old == leaves.len() {
        return if known {
            Vec::new()
        } else {
            vec![root(leaves)]
        };
    }
    let half = split(leaves.len());
    let (left, right) = leaves.split_at(half);
    let (mut proof, other) = if old <= half {
        (subproof(left, old, known), root(right))
    } else {
        (subproof(right, old - half, false), root(left))
    };
    proof.push(other);
    proof
}

/// Where a check has got to: an entry's place in its row of the tree, and the row's last place.
struct Climb(u64, u64);

impl Climb {
    fn up(&mut self) {
        self.0 >>= 1;
        self.1 >>= 1;
    }

    /// Whether the next hash of a proof stands to the left. Skips the rows in which a last entry
    /// stands alone.
    fn joins_left(&mut self) -> bool {
        let left = self.0 & 1 == 1 || self.0 == self.1;
        while left && self.0 & 1 == 0 && self.0 != 0 {
            self.up();
        }
        left
    }
}

/// Whether `path` leads from the entry `leaf` at `index` to the `root` of a log of `size`.
pub fn is_included(leaf: Hash, index: u64, size: u64, path: &[Hash], root: &Hash) -> bool {
    if index >= size {
        return false;
    }
    let (mut at, mut hash) = (Climb(index, size - 1), leaf);
    for other in path {
        if at.1 == 0 {
            return false;
        }
        hash = if at.joins_left() {
            node(other, &hash)
        } else {
            node(&hash, other)
        };
        at.up();
    }
    at.1 == 0 && hash == *root
}

/// Whether `proof` shows that the log with head `new` has only grown since it had head `old`.
/// A head is a size and a root.
pub fn is_extended(old: (u64, &Hash), new: (u64, &Hash), proof: &[Hash]) -> bool {
    if old.0 == 0 || old.0 >= new.0 {
        return proof.is_empty() && (old.0 == 0 || old == new);
    }
    let mut proof = proof.iter();
    let first = if old.0.is_power_of_two() {
        Some(old.1)
    } else {
        proof.next()
    };
    let Some(first) = first else {
        return false;
    };
    let mut at = Climb(old.0 - 1, new.0 - 1);
    while at.0 & 1 == 1 {
        at.up();
    }
    let (mut before, mut now) = (*first, *first);
    for other in proof {
        if at.1 == 0 {
            return false;
        }
        if at.joins_left() {
            (before, now) = (node(other, &before), node(other, &now));
        } else {
            now = node(&now, other);
        }
        at.up();
    }
    at.1 == 0 && before == *old.1 && now == *new.1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Entries and roots published with the reference implementation of RFC 6962.
    const ENTRIES: [&str; 8] = [
        "",
        "00",
        "10",
        "2021",
        "3031",
        "40414243",
        "5051525354555657",
        "606162636465666768696a6b6c6d6e6f",
    ];
    const ROOTS: [&str; 9] = [
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        "6e340b9cffb37a989ca544e6bb780a2c78901d3fb33738768511a30617afa01d",
        "fac54203e7cc696cf0dfcb42c92a1d9dbaf70ad9e621f4bd8d98662f00e3c125",
        "aeb6bcfe274b70a14fb067a5e5578264db0fa9b51af5e0ba159158f329e06e77",
        "d37ee418976dd95753c1c73862b9398fa2a2cf9b4ff0fdfe8b30cd95209614b7",
        "4e3bbb1f7b478dcfe71fb631631519a3bca12c9aefca1612bfce4c13a86264d4",
        "76e67dadbcdf1e10e1b74ddc608abd2f98dfb16fbce75277b5232a127f2087ef",
        "ddb89be403809e325750d3d263cd78929c2942b7942a34b77e122c9594a74c8c",
        "5dc9da79a70659a9ad559cb701ded9a2ab9d823aad2f4960cfe370eff4604328",
    ];

    fn leaves() -> Vec<Hash> {
        let entries = ENTRIES.iter().map(|e| hex::decode(e).expect("test: hex"));
        entries.map(|e| leaf(&e)).collect()
    }

    #[test]
    fn roots_are_the_published_ones() {
        for (size, expected) in ROOTS.iter().enumerate() {
            assert_eq!(
                hex::encode(root(&leaves()[..size])),
                *expected,
                "size {size}"
            );
        }
    }

    #[test]
    fn a_path_proves_its_entry_and_nothing_else() {
        let leaves: Vec<Hash> = (0u8..33).map(|n| leaf(&[n])).collect();
        let other = leaf(b"other");
        for size in 1..=leaves.len() {
            let head = root(&leaves[..size]);
            for index in 0..size {
                let path = inclusion(&leaves[..size], index);
                let ok = |leaf, at, of, path: &[Hash], root| is_included(leaf, at, of, path, root);
                let (at, of) = (index as u64, size as u64);
                assert!(ok(leaves[index], at, of, &path, &head), "{index} of {size}");
                assert!(!ok(other, at, of, &path, &head));
                assert!(!ok(leaves[index], at, of, &path, &other));
                assert!(!ok(leaves[index], of, of, &path, &head));
                assert!(size == 1 || !ok(leaves[index], (at + 1) % of, of, &path, &head));
                assert!(size == 1 || !ok(leaves[index], at, of, &path[1..], &head));
                let longer = [&path[..], &[head]].concat();
                assert!(!ok(leaves[index], at, of, &longer, &head));
            }
        }
    }

    #[test]
    fn growth_is_proven_and_rewriting_is_not() {
        let leaves: Vec<Hash> = (0u8..33).map(|n| leaf(&[n])).collect();
        let mut rewritten = leaves.clone();
        rewritten[0] = leaf(b"rewritten");
        for size in 1..=leaves.len() {
            let new = root(&leaves[..size]);
            for old_size in 0..=size {
                let (from, to) = (old_size as u64, size as u64);
                let old = root(&leaves[..old_size]);
                let proof = consistency(&leaves[..size], old_size);
                assert!(
                    is_extended((from, &old), (to, &new), &proof),
                    "{from} to {to}"
                );
                if old_size == 0 {
                    continue;
                }
                let forged = root(&rewritten[..size]);
                let excuse = consistency(&rewritten[..size], old_size);
                assert!(
                    !is_extended((from, &old), (to, &forged), &excuse),
                    "{from} to {to}"
                );
                assert!(!is_extended((from, &old), (to, &forged), &proof));
                assert!(old_size == size || !is_extended((from, &old), (to, &new), &[]));
            }
        }
        let (small, large) = (root(&leaves[..3]), root(&leaves[..5]));
        assert!(
            !is_extended((5, &large), (3, &small), &[]),
            "a log does not shrink"
        );
    }
}
