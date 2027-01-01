# Caesar - payments and prices (Layer 5)

**Status**: part of the beta. What holds is in [the eight rules](../README.md#what-it-is), notes on single features in [crate-status.toml](crate-status.toml).

One node asks another for money. The other pays through its owner's own provider, a bank, a card
processor or a wallet, and each node signs what its own provider said. Caesar holds nothing: no
account, no coin, no key. What stays is a price point: what something cost the one and brought the
other.

How to use it: [Payments and prices](../docs/guides/PAYMENTS.md).

## Parts

| Module | Purpose |
|--------|---------|
| `exchange` | The signed statements (asked, sent, received, cancelled), and which may follow which |
| `prices` | Reading price points, what a unit goes for, gold as a measure |

What a provider has to answer is in [caesar-sdk](../caesar-sdk/). The node's side, which asks, pays,
tells the other node and keeps the record on its chain, is `blockmatrix/src/payments/`.

```rust
use caesar::exchange::{Exchange, Step};

// Each node applies the same steps, whether it took them itself, heard them or read them again.
let mut exchange = Exchange::begin(asked, check)?;
exchange.apply(&Step::Sent(sent), check)?;
exchange.apply(&Step::Received(received), check)?;
let price = exchange.price_point().expect("both have spoken").read(check)?;
```

- A statement counts only from the node it names, for one exchange, and cannot be replaced.
- The seller's account and the note are not in the signed text, only their hash, so a published price
  does not give them away.
- A price point proves that two nodes signed it, not that they traded.

```bash
cargo test -p caesar
```

## The earlier packet protocol

The Ephemeral Value Protocol, in which value denominated in gold grams travels in short-lived packets,
is still in this crate as a library with unit tests. No node uses it; the separate `caesar` program only
reads its state.

```
Mint (Ingress Gateway) -> Route (Governor-adjusted fees) -> Transit -> Deliver -> Settle (Egress Gateway)
  |                                                                                |
  +-> Hold (congestion/budget)                                                     +-> Fee distribution (80/20 egress/transit)
  +-> Expire (TTL) -> Refund                                                       +-> Conservation check (Input = Output + Fees + Demurrage)
  +-> Dissolve (90-day gravity)
```

**Conservation invariant**: `Input = Output + Fees + Demurrage` (per-settlement tolerance of 0.0001 gold grams; the circuit breaker trips at 0.001 cumulative error). Circuit breaker halts the system if conservation is violated.

- **CaesPacket state machine** -- 11 states: Minted, InTransit, Delivered, Settling, Settled, Held, Stalled, Expired, Refunded, Dissolved, Dispersed
- **Governor PID controller** -- adjusts fees based on velocity, gold deviation, volume, liquidity, and in-transit float; constitutional fee caps per tier (L0=5%, L1=2%, L2=0.5%, L3=0.1%)
- **Tier-based demurrage** -- L0 ~5%/hr, L1 ~0.1%/day, L2 ~0.01%/day, L3 ~0.001%/day; encourages velocity
- **Settlement pipeline** -- validate -> egress adapter -> fee distribution -> conservation check
- **Capacity-based routing** -- bandwidth/buffer/latency/load scoring with operator preferences (tier weights, value range, auto mode)
- **Gold oracle** -- pluggable OracleFeed trait, ManualFeed for alpha, 10% band validation, grams-to-USD conversion
- **Gravity dissolution** -- 90-day timeout, 6-criteria qualification, weighted shard-holder distribution
- **Universal Payment Interface** -- IngressAdapter + EgressAdapter traits (extracted to caesar-sdk)
- **STOQ API** -- 5 handlers: route_packet, node_status, governor_params, effective_rate, health; several answer with placeholders
- **NGauge integration** -- feature-gated: fee distribution signals, Governor throttle, capacity-based routing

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

## License

Business Source License 1.1, Apache License 2.0 from February 16, 2030: see [LICENSE](../LICENSE)
