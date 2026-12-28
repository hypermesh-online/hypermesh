# Caesar - Gold-Denominated Ephemeral Value Protocol (Layer 5)

**Status: Alpha | 37 files | ~13.8K lines | 276 tests | 3 of 39 tracked features working (8%)**

By design, all financial transactions within the HyperMesh ecosystem route **explicitly through CAESAR (Layer 5)**, which serves as an **arbitrary value carrier wave** within the CAESAR bridge; no shipped path does so yet (see Key Features). 

CAESAR is strictly an Ephemeral Value Protocol (EVP) designed to bridge external liquidity rails (fiat bank accounts, external crypto wallets, physical gold) — it is **not** a speculative cryptocurrency, has no global ledger or consensus voting, and requires zero token staking. Value is denominated in gold grams, transmitted as short-lived packets with built-in demurrage, and settled through a conservation-law-enforced pipeline. All normal network traffic (content delivery, DNS queries, telemetry) has zero connection to financial tokens or crypto coins, routing purely across Layer 6 (NGauge).

## Architecture

```
Mint (Ingress Gateway) -> Route (Governor-adjusted fees) -> Transit -> Deliver -> Settle (Egress Gateway)
  |                                                                                |
  +-> Hold (congestion/budget)                                                     +-> Fee distribution (80/20 egress/transit)
  +-> Expire (TTL) -> Refund                                                       +-> Conservation check (Input = Output + Fees + Demurrage)
  +-> Dissolve (90-day gravity)
```

**Conservation invariant**: `Input = Output + Fees + Demurrage` (per-settlement tolerance of 0.0001 gold grams; the circuit breaker trips at 0.001 cumulative error). Circuit breaker halts the system if conservation is violated.

## Key Features

These are library capabilities with unit tests. The `caesar` binary and the HyperMesh daemon currently only read from `CaesarProtocol`: no shipped path mints, routes or settles a packet yet (`crate-status.toml` lists the state of each feature).

- **CaesPacket state machine** -- 11 states: Minted, InTransit, Delivered, Settling, Settled, Held, Stalled, Expired, Refunded, Dissolved, Dispersed
- **Governor PID controller** -- adjusts fees based on velocity, gold deviation, volume, liquidity, and in-transit float; constitutional fee caps per tier (L0=5%, L1=2%, L2=0.5%, L3=0.1%)
- **Tier-based demurrage** -- L0 ~5%/hr, L1 ~0.1%/day, L2 ~0.01%/day, L3 ~0.001%/day; encourages velocity
- **Settlement pipeline** -- validate -> egress adapter -> fee distribution -> conservation check
- **Capacity-based routing** -- bandwidth/buffer/latency/load scoring with operator preferences (tier weights, value range, auto mode)
- **Gold oracle** -- pluggable OracleFeed trait, ManualFeed for alpha, 10% band validation, grams-to-USD conversion
- **Gravity dissolution** -- 90-day timeout, 6-criteria qualification, weighted shard-holder distribution
- **Universal Payment Interface** -- IngressAdapter + EgressAdapter traits (extracted to caesar-sdk)
- **STOQ API** -- 13 handlers: route_packet, node_status, governor_params, effective_rate, health, plus 8 UI-facing placeholders (wallet, balance, transactions, rewards, staking, exchange_rates, analytics, earnings)
- **NGauge integration** -- feature-gated: fee distribution signals, Governor throttle, capacity-based routing

## Modules

| Module | Purpose |
|--------|---------|
| `evp` | CaesPacket, PacketState machine, core EVP types |
| `governor` | PID controller, fee caps, network pressure classification |
| `settlement` | AcceptanceCriteria, settlement execution, dispersed retry |
| `conservation` | Conservation law verification, circuit breaker |
| `routing` | Capacity scoring, operator preferences, Governor-adjusted fees |
| `gold_oracle` | OracleFeed trait, ManualFeed, price band validation |
| `fee_distribution` | 80/20 egress/transit split, bytes-weighted transit allocation |
| `packet_processor` | Validate, handoff with hop/fee tracking, batch processing |
| `holding` | Orbit buffer for congestion/budget-exceeded packets |
| `storage` | PacketRecord, SettlementRecord, metrics, JSON persistence |
| `protocol` | CaesarProtocol coordinator (orchestrates all modules) |
| `upi` | Thin re-exports from caesar-sdk (IngressAdapter, EgressAdapter) |
| `api/stoq_api` | STOQ API handlers wired to CaesarProtocol |
| `cli` | Packet operations, node management commands |

## Quick Start

```bash
# Build
cargo build -p caesar --release

# Run tests
cargo test -p caesar

# Run the STOQ API server
cargo run -p caesar --release
```

## Usage

```rust
use caesar::{CaesarConfig, CaesarProtocol};
use hypermesh_lib::economic::{GoldGrams, MarketTier};
use rust_decimal_macros::dec;

// Initialize protocol coordinator
let mut protocol = CaesarProtocol::new(CaesarConfig::default()).await?;

// Mint a packet
let packet_id = protocol
    .mint_packet(
        sender_id,
        recipient_id,
        GoldGrams::from_decimal(dec!(1.5)),  // value
        GoldGrams::from_decimal(dec!(0.01)), // fee
        MarketTier::L1,
        32,                                  // hop limit
        GoldGrams::from_decimal(dec!(0.1)),  // fee budget
    )
    .await?;

// Route with Governor-adjusted fees
let handoff = protocol
    .route_packet(&packet_id, &candidates, Some(&metrics))
    .await?;
```

## Dependencies

- `hypermesh-lib` -- canonical EVP types (PacketId, GoldGrams, MarketTier, PacketState)
- `caesar-sdk` -- UPI adapter traits (IngressAdapter, EgressAdapter)
- `rust_decimal` -- precise decimal arithmetic for gold gram calculations
- `tokio` -- async runtime

## License

Business Source License 1.1, Apache License 2.0 from February 16, 2030: see [LICENSE](../LICENSE)
