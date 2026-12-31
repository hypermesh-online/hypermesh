<!-- Copyright © 2026 Hypermesh Foundation. All rights reserved. -->

# Post-Quantum Key Distribution

How two HyperMesh nodes come to share a key, what each key protects, and when it ends.

"PQKD" here means post-quantum key *distribution* in software: ML-KEM key exchange authenticated
with FALCON signatures over an ordinary network. It is not quantum key distribution (QKD), which
needs optical hardware.

## The three layers

| Layer | Key exchange | Who it proves | Lifetime |
|---|---|---|---|
| Transport (every STOQ connection) | X25519MLKEM768 in TLS 1.3, no fallback | Nobody: TLS only encrypts | The connection |
| Handshake (first stream of a connection) | None; signs the transport's secret | Both nodes, by FALCON-1024 | The connection |
| Asset key (one shared, encrypted asset) | One-time ML-KEM-1024 key per exchange | Owner and recipient, by FALCON-1024 | Set by the owner, 24 hours by default |

### 1. Transport

A node offers and accepts one key exchange group, X25519MLKEM768 (`stoq/src/transport/pq_tls.rs`).
It combines a classical exchange with ML-KEM-768, and an attacker has to break both. A peer that
cannot do it cannot connect. There is no downgrade to detect, because there is nothing to downgrade
to.

The HTTP/3 servers for browsers (gateway, TrustChain, Catalog) prefer the same group but still
accept classical ones, because not every browser has it.

### 2. Handshake

TLS accepts any certificate between nodes, so on its own it would let a third party sit in the
middle. The bilateral handshake that follows closes that: each FALCON-1024 signature covers the
other side's nonce, the state proof, the signer's role, and a value exported from this one TLS
session (`stoq/src/protocol/bilateral.rs`). A relay has two TLS sessions with two different values,
so the signature it passes on does not verify.

A node's id is the BLAKE3 hash of its first FALCON public key, so an id cannot be claimed with a key
that does not descend from it (next section).

### 3. Asset keys

A Private asset is encrypted once, when it is stored, and its shards can then be held by anyone.
Sharing it means handing over its key (`blockmatrix/src/sharing/key_exchange.rs`):

```text
 owner                                                    recipient
   |  invite: shard map, "ask me for the key"                 |
   |--------------------------------------------------------->|
   |                                                          |  share accept
   |                                                          |  make a one-time ML-KEM-1024 key pair
   |  request: asset, owner, recipient, one-time public key   |
   |<---------------------------------------------------------|  signed (FALCON-1024)
   |  is it shared with this node?                            |
   |  encapsulate to the one-time key                         |
   |  seal the asset key (AES-256-GCM)                        |
   |  grant: KEM ciphertext, sealed key, seconds valid        |
   |--------------------------------------------------------->|  signed (FALCON-1024)
   |                                                          |  open, destroy the one-time secret
   |                                                          |  keep the key, wrapped for itself,
   |                                                          |  until it expires
```

- The invite carries no key. A copy of an invite, or of the shard map, opens nothing.
- The grant's signature and its encryption both cover the whole request, so a grant opens only for
  the request it answers.
- The recipient's one-time secret exists in memory only, and is destroyed when the grant is opened.
  Someone who records the traffic and later steals both nodes' identities still cannot open it.
- Validity is sent as a duration, so the two clocks need not agree.

## The key a node signs with

All signatures are made and checked in one file, `lib/src/sign.rs`. The first byte of every key and
signature names its algorithm. Today there is one: Falcon-1024 as submitted to NIST. The standard
made from it, FIPS 206 (FN-DSA), is still a draft and signs differently, so it will be a second
algorithm with a byte of its own. A node that meets an algorithm it does not know refuses it and says
that a newer version may know it.

**Changing the key.** Stop the node, then:

```bash
hypermesh trustchain new-key
```

The old key signs the new one. From then on the node's public key is its first key followed by each
change, and whoever checks a signature checks every step. The id is the hash of the first key and
stays, and so do the node's assets, shares, certificates and names. The node writes the change into its
own chain and removes the old secret key. A key can be changed eight times.

This is for two cases: moving to another algorithm, and replacing a key that may have been copied.
For the second, know what it does not do:

- A peer refuses the old key once it has met the node with the new one. One that has not cannot know.
- What the old key signs still counts as signed by the node. Nobody can tell a signature from before
  the change from one a thief makes with the old key today.
- The node's Kyber key and the root of its certificates (ECDSA) stay as they are.

If the old key is known to be in other hands, a new node is the better answer.

## The life of a shared key

| Event | What happens |
|---|---|
| `share send --valid-for 24h` | The owner notes that this node may have the key, 24 hours at a time |
| `share accept` | The recipient asks for the key. The owner must be connected; if not, the invite stays |
| `fetch`, key valid | Uses the key held. The owner need not be there |
| Expiry | The recipient's daemon deletes the key, whether or not anyone uses it (it looks every 5 s) |
| `fetch`, key expired | Asks the owner for a new key, over a new one-time exchange |
| `share revoke` | The owner refuses from then on. The key already handed over works until it expires |

The asset itself is not touched by any of this. Its shards and its chain stay where they are, and
the asset opens again as soon as the recipient has a valid key.

Only the owner hands out a key. A recipient cannot share the asset on; `share send` refuses.

A Public or Anonymous asset is stored in the clear and has no key, so nothing about it expires.

## Try it

With two connected nodes, both started with `connect private`:

```bash
# On the owner
hypermesh store report.pdf                       # prints the asset id
hypermesh share send <asset-id> --with <recipient-node-id> --valid-for 1m

# On the recipient
hypermesh share inbox
hypermesh share accept <invite-id>
hypermesh fetch <asset-id> -o report.pdf         # works, also with the owner offline
sleep 70
hypermesh fetch <asset-id> -o report.pdf         # asks the owner for a new key

# On the owner
hypermesh share revoke <asset-id> --with <recipient-node-id>
# Within a minute the recipient's fetch is refused.
```

`--valid-for` takes a number and `s`, `m`, `h` or `d`.

## How it is tested

| Claim | Test |
|---|---|
| Only the hybrid exchange connects | `tests/e2e/run.sh`, scenario `transport`: OpenSSL, not our own code, dials a running node |
| A relayed handshake is refused | `stoq/src/protocol/tests/bilateral.rs`, over real connections |
| Handover, use while the owner is away, expiry, renewal, refusal and revocation | `tests/e2e/run.sh`, scenario `keys`: real daemons |
| A grant opens only for its own request; altered or forged ones are refused | `blockmatrix/src/sharing/tests/key_exchange.rs` |
| A key goes only to the node it was shared with | `blockmatrix/src/sharing/tests/key_desk.rs` |
| A node changes its key twice, the second time to another algorithm, and stays itself; a copy with the old key is refused; a node that does not know the algorithm says so | `tests/e2e/run.sh`, scenario `rekey`, with an algorithm made for the test |
| Signatures of the library used before, PQClean, are still good | `lib/src/tests/sign.rs` |

These are our own tests on one machine. Nobody outside the project has reviewed the protocol.

## What it does not do

- **Take back what was read.** Expiry and revocation are enforced by the recipient's own software. A
  modified node can keep a key, or the opened file. Shutting out a node that already had the key
  means storing the asset again under a new key and sharing that.
- **Hide how large a private asset is.** Its id tells peers nothing: it is a hash keyed with a secret
  of the node that stored it, so a guess at the content cannot be confirmed. The size of its shards
  does show about how large it is.
- **Give messages the same protection.** Direct messages are still encrypted to the recipient's
  long-term Kyber-1024 key. Someone who records one and later steals that key can read it.
- **Use one KEM throughout.** The exchanges above use standardised ML-KEM (FIPS 203). Assets at rest,
  keys a node wraps for itself, and messages use Kyber-1024 as submitted to round 3, which is close
  to ML-KEM-1024 but not compatible with it.
- **Wipe disks.** An expired key is deleted as a file, not overwritten. It was wrapped for the node's
  own Kyber key, so recovering it also takes the node's identity.

## Next example: a session that rolls its keys

Not built. The exchange above already has the parts: a one-time key per request, a validity the
owner sets, renewal, and refusal. A BlockMatrix session would drive them on its own, asking for the
next key before the current one ends and dropping the session when a key is refused. Rolling the
asset's *own* key as well, so that a former member cannot read what comes after, would need the
asset re-encrypted per period.
