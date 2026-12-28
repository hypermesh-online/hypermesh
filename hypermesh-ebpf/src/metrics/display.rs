// Copyright (C) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! The metrics as text.

use super::HyperMeshMetrics;

/// Format metrics for display
impl std::fmt::Display for HyperMeshMetrics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "HyperMesh Intelligence Metrics:")?;
        writeln!(f, "  Proof of State:")?;
        writeln!(
            f,
            "    Total: {}, Success: {}, Failed: {}",
            self.pos_metrics.total_validations,
            self.pos_metrics.successful,
            self.pos_metrics.failed
        )?;
        writeln!(
            f,
            "    Success Rate: {:.2}%",
            self.pos_metrics.success_rate()
        )?;

        writeln!(f, "  Asset Hash:")?;
        writeln!(
            f,
            "    Total: {}, Success: {}, Mismatches: {}",
            self.asset_metrics.total_validations,
            self.asset_metrics.successful,
            self.asset_metrics.hash_mismatches
        )?;
        writeln!(
            f,
            "    Success Rate: {:.2}%",
            self.asset_metrics.success_rate()
        )?;

        writeln!(f, "  Matrix Routing:")?;
        writeln!(
            f,
            "    Total: {}, Success: {}, Path Failures: {}",
            self.routing_metrics.total_validations,
            self.routing_metrics.successful,
            self.routing_metrics.path_failures
        )?;
        writeln!(
            f,
            "    Success Rate: {:.2}%",
            self.routing_metrics.success_rate()
        )?;

        writeln!(f, "  Privacy Modes:")?;
        writeln!(
            f,
            "    Anonymous: {}, Private: {}, Public: {}",
            self.privacy_metrics.anonymous_connections,
            self.privacy_metrics.private_connections,
            self.privacy_metrics.public_connections
        )?;
        writeln!(
            f,
            "    Violations: {}",
            self.privacy_metrics.tier_violations
        )?;

        writeln!(f, "  Transport:")?;
        writeln!(
            f,
            "    Packets: {}, {:.2} pps, {:.2} Gbps",
            self.transport_metrics.total_packets,
            self.transport_metrics.packets_per_second,
            self.transport_metrics.throughput_gbps()
        )?;
        writeln!(
            f,
            "    Drops: {}, AF_XDP Redirects: {}",
            self.transport_metrics.kernel_drops, self.transport_metrics.af_xdp_redirects
        )?;
        writeln!(
            f,
            "    Zero-copy: {}, Memcpy: {}",
            self.transport_metrics.zero_copy_ops, self.transport_metrics.memcpy_ops
        )?;

        Ok(())
    }
}
