# NGauge — The Gauge for Total Set N (Localized Metrics & Collective Reflection - Layer 6)

**Status**: part of the beta. What holds is in [the eight rules](../README.md#what-it-is), notes on single features in [crate-status.toml](crate-status.toml).

**NGauge (N - Gauge)** is the gauge for the total set $N$, measuring $n$ for every $n \in N$. It provides localized metrics, capacity tracking, content receipts, erasure-coding sharding authority, and network routing intelligence for the HyperMesh ecosystem. 

**Strict Separation of Concerns**: Layer 6 (NGauge) is strictly an execution, routing, and metrics layer. **Normal network data traffic has zero connection to financial tokens, cryptocurrency coins, or monetary fees**. Normal packets (DNS queries, content delivery, RPC, telemetry) deal purely with payload bytes, compute cycles, latency, and cryptographic content receipts (BLAKE3). Instead of central telemetry servers or global consensus voting, localized states operate through reflection: a collection of localized node states produce the global state collectively. NGauge useful-work capacity scores are fed into CAESAR (Layer 5) to weight transit rewards and guide the Governor's organic ratio; the Caesar code that consumes them sits behind caesar's off-by-default `ngauge` cargo feature, which no shipped build enables.

## Architecture

```
Normal Network Data Activity (DNS / Content / RPC / Shard Sync - Zero Financial Tokens)
  |-> Content receipts (BLAKE3 hash + timestamp + node id)
  |-> Capacity metrics (bytes, compute, storage, bandwidth, uptime)
  |-> Organic detection (aggregate flow analysis, no per-user tracking)
  |
  +-> Streaming (MetricsFrame protocol, privacy-filtered)
  |     |-> Regional aggregation (multi-node rollup)
  |     +-> Routing intelligence (tensor weight + path recommendations)
  |
  +-> Governor throttle signal (activity score, band/demurrage modifiers feed into Layer 5 CAESAR)
  +-> Marketplace (resource pools, lease contracts, pricing engine)
```

**Privacy model**: Anonymous = nothing shared. Private = capacity + congestion + verification within federation. Public = all 5 payload types mesh-wide. Differential privacy (Laplace noise, epsilon-calibrated) applied to all streamed metrics.

## Key Features

- **Content receipts** -- BLAKE3 hash + timestamp + node id (unsigned), receipt bundles, hash verification
- **Metrics collector** -- compute cycles, bandwidth, latency, receipt density, activity scoring
- **Organic detection** -- pattern-based aggregate flow analysis (whitepaper S16.5), no per-user tracking
- **Governor throttle signal** -- activity score, band modifier, demurrage modifier, organic ratio feedback to Caesar
- **Capacity metrics** -- bytes served, compute delivered, storage, bandwidth, uptime; no trust/reputation
- **Multi-epoch trending** -- EpochTracker, CapacityTrend, AggregatedCapacity over time windows
- **Streaming protocol** -- MetricsFrame with 5 payload types: Capacity, Congestion, Routing, Economic, Verification
- **Differential privacy** -- Laplace noise injection calibrated by epsilon per privacy mode
- **Regional aggregation** -- multi-node metrics rollup for routing decisions
- **Routing intelligence** -- TensorWeightModifier (BlockMatrix integration), PathPolicyRecommendation (STOQ integration)
- **Resource marketplace** -- ResourcePool with sovereign allocation %, LeaseContract lifecycle (Proposed -> Active -> Completed)
- **Pricing engine** -- Governor-adjusted, tier multipliers (L0=1.0, L1=0.8, L2=0.5, L3=0.2), supply-demand scoring
- **Content push** -- opt-in/out recipients, publisher registration, fee-based anti-spam
- **STOQ integration** -- custom METRICS frame type (0xfe000007), feature-gated

## Modules

| Module | Purpose |
|--------|---------|
| `receipt` | Content receipts (BLAKE3 hash, node id, bundles) |
| `metrics` | Capacity collector, activity scoring |
| `compliance` | KYC compliance checker (self-sovereign attestation) |
| `organic_detection` | Speculative vs organic traffic classification |
| `throttle` | Governor throttle signal generation |
| `capacity` | Bytes/compute/storage/bandwidth/uptime tracking |
| `trending` | Multi-epoch aggregation, capacity trends |
| `streaming` | MetricsFrame protocol, publisher/subscriber, privacy filter |
| `routing_intel` | RoutingAdvisor and PathAdvisor traits, TensorWeightModifier |
| `marketplace` | Resource pools, lease contracts, pricing engine, content push |

## Quick Start

```bash
# Build
cargo build -p ngauge

# Run tests
cargo test -p ngauge
```

## Usage

```rust
use ngauge::capacity::CapacityMetrics;
use ngauge::receipt::ContentReceipt;
use ngauge::metrics::MetricsCollector;
use ngauge::streaming::MetricsPublisher;

// Create a content receipt (BLAKE3 hash of the content)
let receipt = ContentReceipt::new(&content, node_id);

// Collect activity metrics
let mut collector = MetricsCollector::new();
collector.record_bandwidth(1024);

// Stream metrics with privacy filtering (None when the privacy mode suppresses the frame)
let mut publisher = MetricsPublisher::new(node_id, privacy_mode, epsilon, interval_secs);
let capacity = CapacityMetrics::new(bytes_served, compute_delivered, storage_bytes, bandwidth_bps, uptime_ratio);
let frame = publisher.publish_capacity(&capacity);
```

What a node publishes itself is a `LoadSnapshot` (`publish_load`): how busy it is, what it keeps for others and what it would still keep. `blockmatrix/src/network/load.rs` measures, sends and reads it.

## Dependencies

- `hypermesh-lib` -- canonical types (NodeId, PrivacyMode, MarketTier)
- `blake3` -- content receipt hashing
- `rust_decimal` -- precise pricing calculations
- `tokio` -- async runtime

## License

Business Source License 1.1, Apache License 2.0 from February 16, 2030: see [LICENSE](../LICENSE)
