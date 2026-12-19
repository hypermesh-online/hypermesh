# TrustChain

Certificate Authority (rcgen X.509 issuance, FALCON-1024 identities and proof signing) with Proof of State validation, binary authentication, and cross-network CA federation for the HyperMesh ecosystem.

**Status**: alpha, 17 of 72 status items working (24%) | 101 files | ~42,800 lines | 453 test functions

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
3. **Certificate Transparency**: Inclusion and consistency proofs for certificate logs across federated CAs without a central consensus ledger. The log in `src/ct/` is a simplified SHA-256 implementation: its root is one hash over all leaf hashes, and its inclusion proof returns only that root.

### Modules

| Module | Purpose |
|--------|---------|
| **CA** | Certificate Authority with issuance, revocation, `SecurityIntegratedCA` |
| **CT** | Certificate Transparency (simplified SHA-256 log, not an RFC 6962 Merkle tree; SCTs, SignedTreeHead) |
| **DNS** | Resolver with STOQ transport (DNS-as-Asset backend not implemented in this crate) |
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
- **X25519MLKEM768**: Hybrid post-quantum key exchange intended for STOQ QUIC tunnels (via aws-lc-rs); not selected in this tree, because every binary installs the rustls ring provider, which has no ML-KEM group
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
6. Optional: join public network via `trust.hypermesh.online` (public alpha unverified since 2026-11-09: health probes timed out)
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
