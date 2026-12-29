# Caesar SDK - payment providers

**Status**: part of the beta. What holds is in [the eight rules](../README.md#what-it-is), notes on single features in [crate-status.toml](crate-status.toml).

What moves the money of a node's owner: a bank, a card processor, a wallet. Caesar holds nothing; the
node asks the provider to pay, whether it paid, and what came.

| Part | |
|---|---|
| `PaymentProvider` | the three questions, and what may be answered |
| `Program` | a provider that is a program of the owner's: JSON in, JSON out |
| `Sandbox` | moves nothing, and everything recorded with it says so |
| `Amount`, `Quantity` | exact decimals with a currency or a unit |

To connect a provider to a node, write a program: [Your provider](../docs/guides/PAYMENTS.md#your-provider)
has the questions and answers, and `tests/e2e/bank.py` is one for a bank that does not exist. To build
one into a node, implement the trait:

```rust
#[async_trait]
impl PaymentProvider for MyBank {
    fn name(&self) -> &str { "My bank" }
    fn is_money(&self) -> bool { true }

    // The same key again is the same payment.
    async fn pay(&self, payment: &Payment) -> Result<Movement, ProviderError> { ... }
    async fn paid(&self, payment: &Payment) -> Result<Option<Movement>, ProviderError> { ... }
    async fn received(&self, payment: &Payment, sent: &Movement)
        -> Result<Option<Movement>, ProviderError> { ... }
}
```

`ProviderError::Refused` means that no money moved. Whatever leaves that open is `Unclear`: the node
then asks `paid` before anybody can pay again.

`IngressAdapter`, `EgressAdapter`, `MeshCreditAdapter` and their mocks are the earlier design, in which
value was locked and settled. No node uses them.

```bash
cargo test -p caesar-sdk
```

## License

Business Source License 1.1, Apache License 2.0 from February 16, 2030: see [LICENSE](../LICENSE)
