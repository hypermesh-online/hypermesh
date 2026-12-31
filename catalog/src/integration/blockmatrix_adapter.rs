// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Adapter that exposes [`CatalogRegistry`] as the blockmatrix-side
//! [`CatalogProvider`] trait.
//!
//!
//! The node's chain grows while the daemon runs (its own types, and those its
//! peers present), so every call first reads what is new.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use blockmatrix::catalog::provider::{
    CatalogDependencyGraph, CatalogDependencyNode, CatalogProvider, CatalogProviderError,
    CatalogType, CatalogTypeDraft, CatalogTypeInfo,
};
use blockmatrix::catalog::{CatalogPackage, PackageDraft, PackageWish};
use blockmatrix::StateProof;
use hypermesh_lib::ContentHash;

use crate::registry::{
    AssetTypeDefinition, CatalogError, CatalogRegistry, DependencyGraph, DependencyNode,
    SearchQuery, SortCriteria, TypeRegistration,
};

/// Adapter wrapping an `Arc<CatalogRegistry>` and exposing the
/// `blockmatrix::catalog::CatalogProvider` trait surface.
///
/// Thin shim: every method delegates to the real registry, mapping the
/// catalog-side types to the blockmatrix mirror types so no `catalog`
/// type ever leaks across the crate boundary.
pub struct CatalogRegistryAdapter {
    inner: Arc<CatalogRegistry>,
}

impl CatalogRegistryAdapter {
    /// Wrap an existing registry. The registry stays under `Arc` so the
    /// adapter can be cheaply cloned and shared with the IPC daemon.
    pub fn new(registry: Arc<CatalogRegistry>) -> Self {
        Self { inner: registry }
    }

    /// Construct the adapter as a `dyn CatalogProvider` trait object
    /// ready to drop into `DaemonState::catalog_registry`.
    pub fn into_provider(self) -> Arc<dyn CatalogProvider> {
        Arc::new(self) as Arc<dyn CatalogProvider>
    }
}

/// Build a fully-wired `CatalogProvider` from a registry.
///
/// Convenience for downstream binaries that need to populate
/// `DaemonState::catalog_registry` at daemon startup. Takes ownership of
/// the registry `Arc` so the same registry can be shared between the
/// adapter and any other in-process catalog surfaces (e.g. the catalog
/// STOQ API server).
pub fn wire_catalog_registry(registry: Arc<CatalogRegistry>) -> Arc<dyn CatalogProvider> {
    CatalogRegistryAdapter::new(registry).into_provider()
}

#[async_trait]
impl CatalogProvider for CatalogRegistryAdapter {
    async fn resolve_dependencies(
        &self,
        root: &ContentHash,
    ) -> Result<CatalogDependencyGraph, CatalogProviderError> {
        let graph = self
            .up_to_date()
            .await?
            .resolve_dependencies(root)
            .await
            .map_err(|e| CatalogProviderError::Registry(e.to_string()))?;
        Ok(map_graph(graph))
    }

    async fn lookup_by_name(
        &self,
        name: &str,
    ) -> Result<Option<CatalogTypeInfo>, CatalogProviderError> {
        let found = self.up_to_date().await?.lookup_type(name).await;
        found.map(type_info).transpose()
    }

    async fn search_local(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<CatalogTypeInfo>, CatalogProviderError> {
        // Drive the real registry's relevance-sorted search and then
        // re-look-up each result to obtain its canonical content hash
        // (search results carry only the type_name + AssetRegistration;
        // the BLAKE3 hash lives on the TypeRegistration record).
        let search_query = SearchQuery {
            query: query.to_string(),
            sort_by: SortCriteria::Relevance,
            limit: limit.max(1),
            offset: 0,
            ..Default::default()
        };
        let registry = self.up_to_date().await?;
        let results = registry
            .search_types(&search_query)
            .await
            .map_err(|e| CatalogProviderError::Registry(e.to_string()))?;

        let mut out: Vec<CatalogTypeInfo> = Vec::with_capacity(results.results.len());
        for r in &results.results {
            let reg = match registry.lookup_type(&r.type_name).await {
                Some(reg) => reg,
                None => continue,
            };
            match parse_hex_hash(&reg.type_hash) {
                Ok(hash) => out.push(CatalogTypeInfo {
                    type_name: reg.type_name,
                    type_hash: hash,
                    version: reg.version,
                }),
                // Skip a row with a malformed stored hash rather than
                // fabricating one. Logged at the registry layer.
                Err(_) => continue,
            }
        }
        Ok(out)
    }

    async fn publish(
        &self,
        draft: CatalogTypeDraft,
        state_proof: &StateProof,
    ) -> Result<CatalogType, CatalogProviderError> {
        let mut definition =
            AssetTypeDefinition::new(draft.name, draft.schema, state_proof.clone());
        definition.metadata.version = draft.version;
        definition.metadata.description = draft.description;
        definition.metadata.tags = draft.tags;
        definition.metadata.license = draft.license;
        for hash in &draft.dependencies {
            let hash = parse_hex_hash(hash).map_err(CatalogProviderError::Refused)?;
            definition.add_dependency(hash);
        }
        let published = self.up_to_date().await?.publish(definition).await;
        let published = published.map_err(provider_error)?;
        let version = TypeRegistration::of(&published).map_err(CatalogError::from);
        Ok(catalog_type(
            version.map_err(provider_error)?,
            Some(published),
        ))
    }

    async fn describe(&self, reference: &str) -> Result<Option<CatalogType>, CatalogProviderError> {
        let registry = self.up_to_date().await?;
        let Some(version) = registry.resolve(reference).await else {
            return Ok(None);
        };
        let definition = registry.version(&version.type_hash).await;
        Ok(Some(catalog_type(version, definition)))
    }

    async fn check(
        &self,
        reference: &str,
        value: &serde_json::Value,
    ) -> Result<CatalogTypeInfo, CatalogProviderError> {
        let held_to = self.up_to_date().await?.check(reference, value).await;
        type_info(held_to.map_err(provider_error)?)
    }

    async fn draft_package(
        &self,
        folder: &Path,
        publisher: &str,
        allow_secrets: bool,
    ) -> Result<PackageDraft, CatalogProviderError> {
        let registry = self.up_to_date().await?;
        let draft = registry.draft_package(folder, publisher, allow_secrets);
        draft.await.map_err(provider_error)
    }

    async fn publish_package(
        &self,
        package: &CatalogPackage,
        state_proof: &StateProof,
    ) -> Result<[u8; 32], CatalogProviderError> {
        let published = self.inner.publish_package(package, state_proof).await;
        published.map_err(provider_error)
    }

    async fn packages(&self) -> Result<Vec<CatalogPackage>, CatalogProviderError> {
        Ok(self.up_to_date().await?.known_packages().await)
    }

    async fn resolve_packages(
        &self,
        wishes: &[PackageWish],
        kept: &[String],
    ) -> Result<Vec<CatalogPackage>, CatalogProviderError> {
        let resolved = self.up_to_date().await?.resolve_packages(wishes, kept);
        resolved.await.map_err(provider_error)
    }
}

impl CatalogRegistryAdapter {
    /// The registry, with everything that is on the chain by now.
    async fn up_to_date(&self) -> Result<&CatalogRegistry, CatalogProviderError> {
        let read = self.inner.refresh().await.map_err(CatalogError::from);
        read.map_err(provider_error)?;
        Ok(&self.inner)
    }
}

fn provider_error(error: CatalogError) -> CatalogProviderError {
    match error {
        CatalogError::Refused(why) => CatalogProviderError::Refused(why),
        CatalogError::Failed(why) => CatalogProviderError::Registry(format!("{why:#}")),
    }
}

fn type_info(version: TypeRegistration) -> Result<CatalogTypeInfo, CatalogProviderError> {
    Ok(CatalogTypeInfo {
        type_hash: parse_hex_hash(&version.type_hash).map_err(CatalogProviderError::Registry)?,
        type_name: version.type_name,
        version: version.version,
    })
}

/// One version of a type, with what `newest`, the type as it is now, says of it.
fn catalog_type(version: TypeRegistration, newest: Option<AssetTypeDefinition>) -> CatalogType {
    let mut described = CatalogType {
        name: version.type_name,
        version: version.version,
        type_hash: version.type_hash,
        schema: version.schema,
        description: None,
        tags: Vec::new(),
        license: None,
        dependencies: Vec::new(),
        publisher: None,
    };
    if let Some(newest) = newest {
        let hex_of = |hash: &ContentHash| hex::encode(hash.as_bytes());
        described.dependencies = newest.dependencies.iter().map(hex_of).collect();
        described.description = newest.metadata.description;
        described.tags = newest.metadata.tags;
        described.license = newest.metadata.license;
        described.publisher = newest.metadata.author;
    }
    described
}

/// Convert a `catalog::registry::DependencyGraph` into the blockmatrix
/// mirror type. Pure data mapping — no async, no fallibility.
fn map_graph(g: DependencyGraph) -> CatalogDependencyGraph {
    CatalogDependencyGraph {
        direct: g.direct.into_iter().map(map_node).collect(),
        transitive: g.transitive.into_iter().map(map_node).collect(),
        missing: g.missing,
    }
}

fn map_node(n: DependencyNode) -> CatalogDependencyNode {
    CatalogDependencyNode {
        type_hash: n.type_hash,
        name: n.name,
        version: n.version,
        depth: n.depth,
    }
}

/// Parse a 64-char hex string into a [`ContentHash`]. Returns an error
/// that says what is wrong with it.
fn parse_hex_hash(hex_str: &str) -> Result<ContentHash, String> {
    if hex_str.len() != 64 {
        return Err(format!(
            "a type's hash is 64 hex characters, not {}",
            hex_str.len()
        ));
    }
    let bytes = hex::decode(hex_str).map_err(|e| format!("not a type's hash: {e}"))?;
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&bytes);
    Ok(ContentHash::from_bytes(arr))
}

#[cfg(test)]
#[path = "tests/blockmatrix_adapter.rs"]
mod tests;
