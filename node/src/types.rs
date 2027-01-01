// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Catalog in the node: the types that its assets are of, and packages, kept on its own chain.

use std::sync::Arc;

use anyhow::{Context, Result};
use blockmatrix::blockchain::node_chain::NodeBlockchain;
use blockmatrix::catalog::PackagesConfig;
use blockmatrix::StateProof;
use catalog::{CatalogRegistry, RegistryConfig, TrustPolicy};
use hypermesh_lib::PrivacyMode;
use tracing::info;

/// Open the types on `chain`, and write the system types that are missing.
///
/// A node cannot register its hardware before its chain says what a CPU is, so
/// this comes right after genesis, and a node that cannot do it does not start.
/// `packages` says whose packages may be installed.
pub(crate) async fn open(
    chain: Arc<NodeBlockchain>,
    proof: &StateProof,
    packages: PackagesConfig,
) -> Result<Arc<CatalogRegistry>> {
    let registry = CatalogRegistry::new(
        PrivacyMode::PRIVATE,
        TrustPolicy {
            allowed_publishers: packages.publishers,
            blocked_publishers: packages.blocked,
            ..TrustPolicy::default()
        },
        RegistryConfig::default(),
    )
    .with_chain(chain);
    registry
        .refresh()
        .await
        .context("read the types on the chain")?;
    let written = registry.install_system_types(proof).await?;
    if written > 0 {
        info!("Catalog: wrote {written} system type(s) to the chain");
    }
    Ok(Arc::new(registry))
}
