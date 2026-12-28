// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Which types a type depends on, declared or referred to in its schema.

use anyhow::Result;
use blockmatrix::assets::AssetRegistration;
use hypermesh_lib::ContentHash;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use super::catalog_registry::{CatalogRegistry, TypeRegistration};
use super::schema_scanner::scan_schema_for_typedef_refs;

/// A single resolved dependency node.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DependencyNode {
    /// Content-addressed typedef hash.
    pub type_hash: ContentHash,
    /// Human-readable typedef name at resolution time.
    pub name: String,
    /// Typedef version at resolution time.
    pub version: String,
    /// BFS distance from the root (root = 0, direct = 1, transitive ≥ 2).
    pub depth: usize,
}

/// Full dependency graph returned by [`CatalogRegistry::resolve_dependencies`].
///
/// `missing` captures any declared/embedded reference that has no registered
/// typedef — honest tracking, NOT silently dropped.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DependencyGraph {
    /// Typedefs the root immediately depends on (depth = 1).
    pub direct: Vec<DependencyNode>,
    /// Typedefs reached via direct deps (depth ≥ 2). Each appears at most
    /// once even if reachable by multiple paths.
    pub transitive: Vec<DependencyNode>,
    /// Declared or embedded hashes that did not resolve to a registered
    /// typedef.
    pub missing: Vec<ContentHash>,
}

impl CatalogRegistry {
    /// Resolve the full dependency graph for a typedef, by content hash.
    ///
    /// Walks declared dependencies AND scanner-discovered embedded refs in BFS
    /// order. Cycles are handled via a visited set — every typedef appears at
    /// most once regardless of how many paths reach it.
    ///
    /// Returns a [`DependencyGraph`] with:
    /// - `direct`: typedefs the root immediately depends on.
    /// - `transitive`: typedefs reached via direct deps (excludes root + direct).
    /// - `missing`: declared/embedded hashes that have no registered typedef.
    ///
    /// If the root itself is not registered, returns a graph whose `missing`
    /// contains only the root hash. No error is raised — missing is honest
    /// state, not a failure.
    pub async fn resolve_dependencies(&self, root: &ContentHash) -> Result<DependencyGraph> {
        if !self.config.enable_dependency_resolution {
            return Ok(DependencyGraph::default());
        }

        // 1. Look up the root typedef. If absent → return with missing: [root].
        let root_hex = hex::encode(root.as_bytes());
        let root_reg = match self.lookup_type_by_hash(&root_hex).await {
            Some(r) => r,
            None => {
                return Ok(DependencyGraph {
                    direct: Vec::new(),
                    transitive: Vec::new(),
                    missing: vec![*root],
                });
            }
        };

        // 2. Compute direct dependencies = declared ∪ embedded.
        let direct_hashes = self.deps_for(&root_reg, Some(root)).await;

        // 3. BFS. Track visited by ContentHash so cycles terminate.
        let mut direct: Vec<DependencyNode> = Vec::new();
        let mut transitive: Vec<DependencyNode> = Vec::new();
        let mut missing: Vec<ContentHash> = Vec::new();
        let mut visited: HashSet<ContentHash> = HashSet::new();
        visited.insert(*root);

        // Mark all direct hashes as visited up front so a direct dep does not
        // re-appear in transitive when reached via a sibling.
        let mut direct_set: HashSet<ContentHash> = HashSet::new();
        for h in &direct_hashes {
            direct_set.insert(*h);
            visited.insert(*h);
        }

        // Resolve direct nodes.
        let mut queue: std::collections::VecDeque<(ContentHash, usize)> =
            std::collections::VecDeque::new();
        for h in &direct_hashes {
            let hex_h = hex::encode(h.as_bytes());
            match self.lookup_type_by_hash(&hex_h).await {
                Some(reg) => {
                    direct.push(DependencyNode {
                        type_hash: *h,
                        name: reg.type_name.clone(),
                        version: reg.version.clone(),
                        depth: 1,
                    });
                    queue.push_back((*h, 1));
                }
                None => missing.push(*h),
            }
        }

        // BFS transitive layers.
        while let Some((parent_hash, depth)) = queue.pop_front() {
            let parent_hex = hex::encode(parent_hash.as_bytes());
            let parent_reg = match self.lookup_type_by_hash(&parent_hex).await {
                Some(r) => r,
                None => continue, // already counted as missing above
            };
            let child_hashes = self.deps_for(&parent_reg, Some(&parent_hash)).await;
            for ch in child_hashes {
                if !visited.insert(ch) {
                    continue; // already seen — cycle or shared dep
                }
                let ch_hex = hex::encode(ch.as_bytes());
                match self.lookup_type_by_hash(&ch_hex).await {
                    Some(child_reg) => {
                        let node = DependencyNode {
                            type_hash: ch,
                            name: child_reg.type_name.clone(),
                            version: child_reg.version.clone(),
                            depth: depth + 1,
                        };
                        // Direct set is already populated; everything else
                        // discovered here is transitive.
                        if direct_set.contains(&ch) {
                            // Should not happen because direct_set entries
                            // are pre-inserted into visited, but keep the
                            // branch for defensive symmetry.
                            continue;
                        }
                        transitive.push(node);
                        queue.push_back((ch, depth + 1));
                    }
                    None => missing.push(ch),
                }
            }
        }

        Ok(DependencyGraph {
            direct,
            transitive,
            missing,
        })
    }

    /// Compute the union of declared + scanner-discovered dependencies for a
    /// registered typedef. `self_hash` is excluded from scanner results so a
    /// schema that mentions its own hash does not self-depend.
    async fn deps_for(
        &self,
        reg: &TypeRegistration,
        self_hash: Option<&ContentHash>,
    ) -> Vec<ContentHash> {
        // Declared dependencies live on the full `AssetTypeDefinition`, not
        // on `TypeRegistration` (which is the wire/cache record).
        let mut out: Vec<ContentHash> = Vec::new();
        let mut seen: HashSet<ContentHash> = HashSet::new();

        if let Some(def) = self.get_type_definition(&reg.type_name).await {
            for dep in &def.dependencies {
                if seen.insert(*dep) {
                    out.push(*dep);
                }
            }
        }

        // Scan the registered schema for embedded BLAKE3 refs.
        let schema_bytes = match serde_json::to_vec(&reg.schema) {
            Ok(v) => v,
            Err(_) => return out,
        };
        let embedded = scan_schema_for_typedef_refs(&schema_bytes, self, self_hash).await;
        for h in embedded {
            if seen.insert(h) {
                out.push(h);
            }
        }
        out
    }

    /// Compatibility shim: resolve dependencies by typedef NAME and return the
    /// direct-dep [`AssetRegistration`]s. Used by the library resolver during
    /// the migration to content-addressed deps.
    ///
    /// Prefer [`Self::resolve_dependencies`] (by hash) for new code.
    pub async fn resolve_dependencies_by_name(
        &self,
        type_name: &str,
    ) -> Result<Vec<AssetRegistration>> {
        if !self.config.enable_dependency_resolution {
            return Ok(Vec::new());
        }

        let reg = match self.lookup_type(type_name).await {
            Some(r) => r,
            None => return Ok(Vec::new()),
        };
        let mut root_bytes = [0u8; 32];
        match hex::decode(&reg.type_hash) {
            Ok(bs) if bs.len() == 32 => root_bytes.copy_from_slice(&bs),
            _ => return Ok(Vec::new()),
        }
        let root = ContentHash::from_bytes(root_bytes);

        let graph = self.resolve_dependencies(&root).await?;
        let index = self.index.read().await;
        let regs: Vec<AssetRegistration> = graph
            .direct
            .iter()
            .filter_map(|node| index.get(&node.name).cloned())
            .collect();
        Ok(regs)
    }
}

#[cfg(test)]
#[path = "tests/dependencies.rs"]
mod tests;
