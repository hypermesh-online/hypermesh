// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! A signing node with a registry over its own chain, for the registry's tests.

use std::sync::Arc;

use blockmatrix::blockchain::NodeBlockchain;
use blockmatrix::identity::FalconIdentity;
use blockmatrix::matrix::coordinate::MatrixCoordinate;
use blockmatrix::StateProof;
use hypermesh_lib::PrivacyMode;
use serde_json::Value;
use trustchain::proof_of_state::StateProofOps;

use super::{AssetTypeDefinition, CatalogRegistry, RegistryConfig, TrustPolicy};

pub(super) struct Node {
    pub id: String,
    pub chain: Arc<NodeBlockchain>,
}

impl Node {
    pub fn new() -> Self {
        let identity = FalconIdentity::generate();
        let id = identity.node_id.clone();
        let coordinate = MatrixCoordinate::new(1, 2, 3).expect("test: coordinate");
        let chain = NodeBlockchain::new(coordinate).with_signer(Arc::new(identity));
        let chain = Arc::new(chain);
        Self { id, chain }
    }

    /// A registry that has read the node's chain, as after a start.
    pub async fn registry(&self) -> CatalogRegistry {
        let policy = TrustPolicy::default();
        let registry =
            CatalogRegistry::new(PrivacyMode::PRIVATE, policy, RegistryConfig::default())
                .with_chain(self.chain.clone());
        registry.refresh().await.expect("test: read the chain");
        registry
    }

    pub async fn proof(&self) -> StateProof {
        let proof = StateProof::generate_from_network(&self.id).await;
        proof.expect("test: state proof")
    }

    /// A definition that this node could publish.
    pub async fn draft(&self, name: &str, version: &str, schema: Value) -> AssetTypeDefinition {
        let mut draft = AssetTypeDefinition::new(name.into(), schema, self.proof().await);
        draft.metadata.version = version.into();
        draft
    }
}
