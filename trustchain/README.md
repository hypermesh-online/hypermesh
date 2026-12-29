# TrustChain

The certificate authority, certificate transparency log and proofs behind each asset: every node is the authority of its own assets. Also FALCON-1024 identities, Proof of State signing and validation.

**Status**: part of the beta. What holds is in [the eight rules](../README.md#what-it-is), notes on single features in [crate-status.toml](crate-status.toml).

## Core Architecture

TrustChain implements the HyperMesh trust layer where every node is its own DNS provider first, with optional blockchain registration for CAESAR rewards. DNS names are blockchain assets requiring full Proof of State validation (PoSpace/PoStake/PoWork/PoTime).

### Binary Authentication

Authentication is binary -- pass or fail. The authenticators below return no trust scores, reputation floats, or graduated levels. Not yet aligned with that rule: `SecurityMonitor` computes a float `security_score` with a 0.8 cutoff, `ByzantineDetector` keeps a per-node `byzantine_confidence`, and federation peers carry Full/Conditional/Untrusted levels.

- `BinaryAuthenticator` -- pass/fail with revocation list (replaced `TrustScorer`)
- `FourProofValidator` -- binary pass/fail validation of all four proofs (`StateAuthenticator` in this crate is a constructor-only struct; the traits of that name live in blockmatrix)
- `PublisherAuthenticator` -- binary publisher validation (no reputation scoring); defined in the catalog crate

### Merkle Trees: Namespace Branching, Merging & Mirror Attestation (No Consensus)

HyperMesh does NOT implement consensus (no quorums, no PBFT, no voting). The state simply is what it is.

Merkle trees in HyperMesh exist exclusively to enable:
1. **Branching and Merging of Sovereign Namespaces**: Allowing domain hierarchies and DNS asset trees to fork, branch, delegate, and merge independently across local chains. No namespace Merkle code exists in this crate.
2. **Mirror and Reflector Attestation Sets**: Providing a 32-byte BLAKE3 Merkle root and O(log n) membership proofs for individual asset mirrors (`MirrorSeal` / `MembershipProof` / `MerkleStep`) across the mesh without full-chain synchronization. These types live in `lib/src/attestation.rs` and are applied by blockmatrix, not by this crate.
3. **Certificate Transparency**: Inclusion and consistency proofs for certificate logs across federated CAs without a central consensus ledger. `src/ct/log.rs` is an RFC 6962 tree with signed heads, on every node; the older `src/ct/mod.rs` hashes all leaf hashes into one and is used by no program.

### Certificates for assets

`src/ca/asset/`: whoever an asset is shared with orders a certificate from its owner, for a key of its own. The owner checks the order (its fresh challenge, all four proofs, the signature, the share, names and addresses), signs it with the root it made and proved its own when it first started (`own_proof.rs`), and enters it in its log, revocations too. A node that saw an earlier head notices an entry that was taken out. The node carries this between nodes (`blockmatrix/src/certificates/`); commands are in [PRIVATE_NETWORK.md](../docs/guides/PRIVATE_NETWORK.md#inspecting-certificates).

`signed_file.rs` signs a text file with the same root and a state proof made for that file: `hypermesh trustchain sign` and `verify`. Releases are signed that way.

The older CA (`TrustChainCA`, the two servers, federation, threshold, CRL, OCSP) stays in the tree and issues nothing.

### Modules

| Module | Purpose |
|--------|---------|
| **CA** | `asset/`: the authority of a node's own assets. The rest: the older CA with revocation, `SecurityIntegratedCA` |
| **CT** | `log.rs`, `tree.rs`: append-only RFC 6962 log. The rest: the older flat log and SCTs |
| **DNS** | Resolver with STOQ transport; asks outside servers only if some are configured. Names of assets are kept by the nodes (`blockmatrix/src/dns/local_names.rs`) |
| **Proof of State** | Four-proof validation (PoSpace/PoStake/PoWork/PoTime), BLAKE3 content hashing |
| **Security** | Binary authentication, Byzantine detection, monitoring |
| **Rotation** | Certificate rotation scheduler with background task |
| **OCSP** | Responder with FALCON-1024 signed responses |
| **CRL** | Generator and distributor |
| **Threshold** | Shamir Secret Sharing over GF(256), ThresholdSigner wraps FALCON-1024 key splitting |
| **Federation** | Cross-network CA federation (peer management, Full/Conditional/Untrusted trust levels) |
| **HTTP/3** | Server with 9 endpoints routed to handler functions and 8 stub routes |

### Cryptography
- **FALCON-1024**: Post-quantum signing for node identity, Proof of State envelopes, OCSP responses and key rotation entries; X.509 certificates are signed by rcgen (ECDSA), not FALCON
- **Kyber-1024**: Key encapsulation for asset encryption
- **X25519MLKEM768**: Hybrid post-quantum key exchange (aws-lc-rs). STOQ connections use nothing else; the HTTP/3 server prefers it and still accepts classical groups from browsers
- **BLAKE3**: Content hashing for Proof of State and node IDs; the certificate transparency log uses SHA-256

### Privacy Model

PrivacyMode is a struct with 3 presets (transport layer, independent from blockchain state replication):

| PrivacyMode | Validation | Certificate Mode |
|-------------|------------|-----------------|
| **Anonymous** | None | Ephemeral self-signed (no CA/CT) |
| **Private** | Peer attestation | TrustChain-issued (bounded group) |
| **Public** | Full Proof of State | TrustChain-issued (global CA) |

### Proof of State

Every DNS asset and certificate operation requires ALL FOUR proofs:
- **PoSpace (WHERE)**: Network location and topology position in matrix
- **PoStake (WHO)**: Identity, ownership, and authorization (no stake amount)
- **PoWork (WHAT)**: BLAKE3 hash of the work performed (not a capacity measure)
- **PoTime (WHEN)**: Temporal ordering and registration timestamp

### Node Bootstrap
1. Create genesis block on boot (no network required)
2. Generate local identity (cryptographic keypair)
3. Initialize local DNS namespace
4. Establish matrix position
5. Node is fully functional for localhost operations
6. Optional: join public network via `trust.hypermesh.online`
7. Optional: register DNS on blockchain for CAESAR rewards

## Quick Start

```bash
cargo build -p trustchain --release
cargo test -p trustchain
```

## Recent Changes
- **Production binary hardening**: Config loading, graceful shutdown, signal handling
- **Recovery commitment**: HKDF-SHA512 + BLAKE3 commitment scheme implemented

## Integration

- **STOQ**: Certificates for QUIC/TLS encryption (not verified outside the Public network strategy), FALCON-1024 handshake signing
- **BlockMatrix**: Asset system integration, DNS-as-Asset registration
- **Caesar**: Economic incentives for DNS resolution services (no Caesar integration code exists)
- **Gateway**: Federation bridge between networks at `trust.hypermesh.online` (deployment unverified since 2026-11-09)

## License

Business Source License 1.1
