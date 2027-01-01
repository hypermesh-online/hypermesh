// Copyright (c) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The report of a node's self-check; nothing fills it in yet.

pub mod types;

pub use types::*;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[tokio::test]
    async fn test_validation_result() {
        let passed = ValidationResult::Passed {
            message: "Test passed".to_string(),
            duration_ms: 100,
        };
        assert!(passed.is_passed());
        assert!(!passed.is_failed());

        let failed = ValidationResult::Failed {
            reason: "Test failed".to_string(),
            details: vec![],
        };
        assert!(!failed.is_passed());
        assert!(failed.is_failed());
    }

    #[tokio::test]
    async fn test_validation_report() {
        let mut results = HashMap::new();
        results.insert(
            "test1".to_string(),
            ValidationResult::Passed {
                message: "OK".to_string(),
                duration_ms: 10,
            },
        );
        results.insert(
            "test2".to_string(),
            ValidationResult::Failed {
                reason: "Error".to_string(),
                details: vec![],
            },
        );

        let report = ValidationReport {
            id: "test".to_string(),
            timestamp: std::time::SystemTime::now(),
            total_validations: 2,
            passed: 1,
            failed: 1,
            skipped: 0,
            results,
            component_status: HashMap::new(),
            performance: PerformanceValidation {
                avg_processing_time_ms: 100,
                avg_retrieval_time_ms: 50,
                deduplication_rate: 0.9,
                avg_network_latency_ms: 25,
                storage_efficiency: 0.85,
                meets_targets: true,
            },
            success: false,
        };

        assert!(!report.all_healthy());
        assert_eq!(report.get_failures().len(), 1);
    }
}
