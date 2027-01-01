// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Types: a type is a name and a JSON Schema that its values must fit.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::client::{to_json, HyperMeshClient};
use crate::error::SdkError;

/// A type as its publisher writes it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TypeDraft {
    /// Unique per node; letters, digits and `. _ - /`.
    pub name: String,
    /// Semantic version. Each one must be higher than the last.
    pub version: String,
    /// The JSON Schema that values must fit.
    pub schema: Value,
    /// Hashes (hex) of the types it builds on.
    pub dependencies: Vec<String>,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub license: Option<String>,
}

impl TypeDraft {
    pub fn new(name: &str, version: &str, schema: Value) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
            schema,
            dependencies: Vec::new(),
            description: None,
            tags: Vec::new(),
            license: None,
        }
    }
}

/// A type as a node knows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogType {
    /// Its name; `name@<node id>` for one that a peer published.
    pub name: String,
    pub version: String,
    /// BLAKE3 (hex) of the schema.
    pub type_hash: String,
    pub schema: Value,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub license: Option<String>,
    pub dependencies: Vec<String>,
    /// The node that published it. A system type has none.
    pub publisher: Option<String>,
}

/// A type found by [`CatalogApi::search`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TypeMatch {
    pub name: String,
    pub version: String,
    pub type_hash: String,
}

/// See [`HyperMeshClient::catalog`].
#[derive(Debug, Clone, Copy)]
pub struct CatalogApi<'a> {
    pub(crate) client: &'a HyperMeshClient,
}

impl CatalogApi<'_> {
    /// Publish a type as this node. Every connected peer learns of it.
    pub async fn publish(self, draft: &TypeDraft) -> Result<CatalogType, SdkError> {
        self.client.call("catalog.publish", to_json(draft)?).await
    }

    /// The type with this name, `name@<node id>`, or schema hash.
    pub async fn get(self, reference: &str) -> Result<CatalogType, SdkError> {
        let params = json!({ "type": reference });
        self.client.call("catalog.get", params).await
    }

    /// The types whose name contains `query`: this node's, the system's, and
    /// those its peers published.
    pub async fn search(self, query: &str) -> Result<Vec<TypeMatch>, SdkError> {
        let params = json!({ "query": query });
        self.client
            .call_list("catalog.search", params, "matches")
            .await
    }
}
