<!-- Copyright © 2026 Hypermesh Foundation. All rights reserved. -->

# Writing Assets with the Rust SDK

`hypermesh-sdk` lets a Rust program publish types, write assets of those types, send them into the matrix, and control who sees them. It talks to the node running on the same machine, over the node's socket; it does no networking of its own.

Everything here is run by the beta gate (`tests/e2e/run.sh`, scenario `sdk`) against real nodes. So far that is two nodes on one machine, not two machines.

## Start two nodes on one machine

Build the node and the examples:

```bash
cargo build -p hypermesh-node -p hypermesh-sdk --bin hypermesh --examples
```

Each node needs its own data folder, port and socket. In one terminal, node a:

```bash
export HYPERMESH_SOCK=$HOME/hm-try/a.sock
target/debug/hypermesh --data-dir ~/hm-try/a --stoq-port 9301 --stoq-bind-address ::1 \
    --network-id try-it --bootstrap '[::1]:9302' connect private --foreground
```

In another, node b:

```bash
export HYPERMESH_SOCK=$HOME/hm-try/b.sock
target/debug/hypermesh --data-dir ~/hm-try/b --stoq-port 9302 --stoq-bind-address ::1 \
    --network-id try-it --bootstrap '[::1]:9301' connect private --foreground
```

It does not matter which starts first. `hypermesh peer list`, with the same `HYPERMESH_SOCK`, shows whether they found each other.

## Run the example

```bash
target/debug/examples/vehicle ~/hm-try/a.sock ~/hm-try/b.sock '[::1]:9302'
```

[`vehicle.rs`](../../hypermesh-sdk/examples/vehicle.rs) does the following, checks each step on both nodes, and stops at the first thing that is not as it should be:

1. Node a publishes a type `Vehicle`, a JSON Schema. A value that does not fit is refused.
2. Node a writes a public vehicle. The reply says which shard went to which cell of the matrix. Node b learns of the asset, reads it, and finds that it fits its type.
3. Node a writes a private vehicle. Node b does not learn that it exists, until a shares it for an hour and b accepts. Then a revokes the share.
4. Node a writes a vehicle for its own device. None of its shards leave, and b never hears of it.
5. Node a drops b and writes another public vehicle. Node b learns of it only once a has connected to it again.

[`tour.rs`](../../hypermesh-sdk/examples/tour.rs) calls the rest: status, topology, messages, names, domains, dashboards, the chain and the configuration.

To start over, stop both nodes and delete `~/hm-try`.

## Your own program

Beside a clone of this repository, in a folder of its own:

```toml
[dependencies]
hypermesh-sdk = { path = "../hypermesh/hypermesh-sdk" }
serde_json = "1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust
use hypermesh_sdk::api::asset::Controls;
use hypermesh_sdk::api::catalog::TypeDraft;
use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), hypermesh_sdk::SdkError> {
    let node = hypermesh_sdk::HyperMeshClient::connect_local().await?;

    let schema = json!({ "type": "object", "required": ["vin"] });
    node.catalog().publish(&TypeDraft::new("Vehicle", "1.0.0", schema)).await?;

    let car = json!({ "vin": "WVWZZZ1JZXW000001" });
    let stored = node.asset().write("Vehicle", &car, Controls::public()).await?;
    for shard in &stored.placements {
        println!("shard {} is at {}", shard.shard, shard.coordinate);
    }
    Ok(())
}
```

`connect_local` looks for the socket where the `hypermesh` command does: `$HYPERMESH_SOCK`, then `$XDG_RUNTIME_DIR/hypermesh/ctl.sock` or `~/.hypermesh/ctl.sock`, and if no node answers there, `/run/hypermesh/ctl.sock`, where the installed service is.

## The controls

Privacy and scope are chosen per asset and do not depend on each other.

| Controls | Peers learn that it exists | Peers can read it |
|---|---|---|
| `Controls::public()` | yes | yes |
| `Controls::private()` | those it is shared with | those it is shared with, while their key is valid |
| `Controls::public().on_this_device()` | no | no |
| `Controls::private().on_this_device()` | no | no |
| `Controls::default()` | as private on a private node, as public on any other | the same |

Good to know:

- Peers do not learn that a private asset exists. A node that keeps shards of one sees sealed pieces, their size, when they came and from which node, and who gets them when the owner is away. Whoever it is shared with gets its key, its record and the list of who keeps its shards from the owner.
- The controls are fixed when the asset is written. Writing the same content again changes nothing, whatever the controls; `Stored::already_stored` says so.
- A type you publish is visible to every connected peer.
- A type's full name is `name@<node id of its publisher>`. The bare name means your own type, or one that every node has.
- Without a connected peer the shards stay on this node, and `placements` is empty.
- `known_by` is how many connected nodes know of the asset when the call returns. If it is 0, nobody else finds it until this node has told one: `warning` says so. Nobody is told of a private asset, so there it is always 0, without a warning.

## Data that changes

An asset never changes: its id is the hash of its content. A changed value is a new asset, and a name says which one counts:

```rust
let stored = node.asset().write("Todo", &list, Controls::private()).await?;
node.dns().register_for(&stored.asset_id, "our-list", Ipv6Addr::LOCALHOST).await?;
```

Registering the name again moves it to the new asset. Another node asks with `find("our-list", Some(<your node id>))` and is told if the asset is public or shared with it. Three things to plan for:

- Every version is shared by itself. Whoever loses access keeps what they had until their key runs out.
- Nothing can be deleted yet, and another node keeps track of about 1,200 assets of one author. After that, `Stored::warning` says so.
- Two programs that change the same thing at once do not notice each other: the later one wins. Let one program write.

The network is controlled with `node.network()`: `peers()`, `connect(address, expected_node_id)`, `disconnect(node_id)` and `disconnect_at(address)`. The node keeps a link you made, also after a restart, and goes on calling whoever does not answer. A dropped peer stays out, also after a restart, until you connect to it again.

Sharing is `node.share()`: `send`, `list` (who may open what), `inbox`, `accept`, `reject`, `revoke`. How the keys are handed over, expire and are renewed is in [Post-Quantum Key Distribution](../PQKD.md).

A node that an asset is shared with can get a TLS certificate for it from the owner: `node.certificate()` has `issue`, `validate`, `revoke` and `held`. Names for assets are `node.dns().register_for(asset, name, address)`; `find(name, owner)` asks the connected nodes too.

Files go in and out with `node.asset()`: `store(path, controls)`, `fetch(id)` and `fetch_to(id, path)`. Your program reads and writes them. The node is sent their bytes and opens no file that somebody names.

Folders of files are published and installed with `node.package()`: `publish(folder)`, `install(wanted, into)`, `versions(name)` and `list()`. What a package is: [Types and Packages in Your Network](PRIVATE_CATALOG.md).

With `node.caesar()` a node asks another for money (`request`), pays (`pay`), and says what something goes for (`prices`); also `cancel`, `show` and `list`. How payments work, and what a price proves: [Payments and prices](PAYMENTS.md).

## Errors

Every call returns `SdkError`. `Rpc` is the node's own refusal, with its reason in words. `Connection` means that no node is listening at the socket. `Timeout` means no answer in time, 30 seconds unless set with `with_timeout`.

The words are for people. A program asks the error with `why()`, or reads the code if it talks to the socket itself:

| `why()` | Code | What it means | What to do |
|---|---|---|---|
| `Invalid` | -32602 | It was asked wrongly | Ask otherwise |
| `NotFound` | -32001 | This node does not know of it | Nothing, or wait until a peer tells of it |
| `Refused` | -32002 | Somebody has to allow it first, or did not want it | Ask them |
| `NotReachable` | -32003 | Who is needed for it is not there | Try again later |
| none | -32603 | Something is wrong with the node itself | See its log |

`find`, `resolve` and `block` return `None`, or an empty list, for what is not known. The socket speaks JSON-RPC 2.0, one request per line; an `id` may be a number or a text.

A command this SDK has no typed call for can be sent with `raw_call(method, params)`.

## Not there yet

- Being told of events as they happen. A program has to ask.
- Reading more than 1 MiB into memory with `fetch`. Use `fetch_to`, which writes a file.
- Joining a domain's network: the node does not check invitations yet.
- Running anything on another node.
