// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Finding types by name, tag and author.

use anyhow::Result;
use blockmatrix::assets::AssetRegistration;
use serde::{Deserialize, Serialize};

use super::catalog_registry::CatalogRegistry;

/// Search query
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchQuery {
    /// Search terms
    pub query: String,

    /// Asset type filter
    pub asset_type: Option<String>,

    /// Tag filters
    pub tags: Vec<String>,

    /// Author filter
    pub author: Option<String>,

    /// Version constraints
    pub version: Option<String>,

    /// Date range filter
    pub date_range: Option<DateRange>,

    /// Sort criteria
    pub sort_by: SortCriteria,

    /// Maximum results to return
    pub limit: usize,

    /// Offset for pagination
    pub offset: usize,
}

/// Sort criteria for search results
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub enum SortCriteria {
    #[default]
    Relevance,
    Name,
    Rating,
    Downloads,
    Updated,
    Published,
}

/// Date range filter
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DateRange {
    pub start: Option<chrono::DateTime<chrono::Utc>>,
    pub end: Option<chrono::DateTime<chrono::Utc>>,
}

impl Default for SearchQuery {
    fn default() -> Self {
        Self {
            query: String::new(),
            asset_type: None,
            tags: Vec::new(),
            author: None,
            version: None,
            date_range: None,
            sort_by: SortCriteria::default(),
            limit: 20,
            offset: 0,
        }
    }
}

/// Search result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    /// Type name
    pub type_name: String,

    /// Asset ID
    pub asset_id: AssetRegistration,

    /// Relevance score (0.0 - 1.0)
    pub score: f64,

    /// Publisher authentication status
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher_authenticated: Option<bool>,
}

/// Search results
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResults {
    /// Matching results
    pub results: Vec<SearchResult>,

    /// Total count (before limit)
    pub total_count: usize,

    /// Original query
    pub query: SearchQuery,
}

impl CatalogRegistry {
    /// Search types by query with multi-factor relevance scoring
    pub async fn search_types(&self, query: &SearchQuery) -> Result<SearchResults> {
        let index = self.index.read().await;
        let defs = self.type_definitions.read().await;

        let mut matching_types = Vec::new();
        let query_lower = query.query.to_lowercase();

        for (type_name, asset_id) in index.iter() {
            let name_lower = type_name.to_lowercase();

            // Name matching score (0.0 - 0.5)
            let name_score = if query.query.is_empty() {
                0.3 // Neutral for browse-all queries
            } else if name_lower == query_lower {
                0.5 // Exact match
            } else if name_lower.starts_with(&query_lower) {
                0.4 // Prefix match
            } else if name_lower.contains(&query_lower) {
                0.25 // Contains
            } else {
                continue; // No match at all
            };

            // Metadata-based scoring (0.0 - 0.5)
            let metadata_score = if let Some(def) = defs.get(type_name) {
                let mut ms = 0.0f64;
                // Tag match bonus
                if !query.tags.is_empty() {
                    let tag_matches = def
                        .metadata
                        .tags
                        .iter()
                        .filter(|t| query.tags.iter().any(|qt| qt.eq_ignore_ascii_case(t)))
                        .count();
                    ms += (tag_matches as f64 / query.tags.len().max(1) as f64) * 0.2;
                }
                // Author match bonus
                if let Some(ref qa) = query.author {
                    if def.metadata.author.as_deref() == Some(qa.as_str()) {
                        ms += 0.1;
                    }
                }
                // Recency bonus (newer = higher, max 0.1)
                let age_days = (chrono::Utc::now() - def.metadata.created_at)
                    .num_days()
                    .max(0) as f64;
                ms += 0.1 * (1.0 / (1.0 + age_days / 30.0));
                // Version count bonus (more versions = more established, max 0.1)
                ms += 0.1 * (def.metadata.version_count.min(10) as f64 / 10.0);
                ms
            } else {
                0.0
            };

            let total_score = (name_score + metadata_score).min(1.0);

            matching_types.push(SearchResult {
                type_name: type_name.clone(),
                asset_id: asset_id.clone(),
                score: total_score,
                publisher_authenticated: None,
            });
        }

        // Sort by requested criteria
        match query.sort_by {
            SortCriteria::Relevance => {
                matching_types.sort_by(|a, b| {
                    b.score
                        .partial_cmp(&a.score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            }
            SortCriteria::Name => {
                matching_types.sort_by(|a, b| a.type_name.cmp(&b.type_name));
            }
            _ => {
                // Rating, Downloads, Updated, Published - sort by score as fallback
                matching_types.sort_by(|a, b| {
                    b.score
                        .partial_cmp(&a.score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            }
        }

        // Apply pagination
        let total_matching = matching_types.len();
        if query.offset > 0 {
            matching_types = matching_types.into_iter().skip(query.offset).collect();
        }
        matching_types.truncate(query.limit);

        Ok(SearchResults {
            results: matching_types,
            total_count: total_matching,
            query: query.clone(),
        })
    }
}
