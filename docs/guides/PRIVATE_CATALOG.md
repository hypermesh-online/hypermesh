<!-- Copyright © 2026 Hypermesh Foundation. All rights reserved. -->

# Types and Packages in Your Network

Every node carries a Catalog on its own chain. It holds two things that nodes publish for each other:

- **types**: what an asset is, as a JSON Schema
- **packages**: folders of files, in versions, with what they need

There is no Catalog server to run. What a node publishes reaches every connected peer of its network and nobody else, and stays available while the publisher is away, as long as peers have it.

> Tested between nodes on one machine (`tests/e2e/run.sh`, scenarios `types`, `write` and `package`). The first two also ran between two machines, and a package was installed from `trust.hypermesh.online`. The separate `catalog-server` has no registry behind it and is not needed for any of this. Not there yet: private packages, `tag`, `prune`, and sharing packages between two networks.

## Names

`tool@<node id>` is the package `tool` of that node, everywhere. The bare name `tool` means your own. The same holds for types. A name belongs to the node that publishes it, and only that node can add a version: the entry on its chain is signed with its key.

## Types

```bash
hypermesh catalog publish Car --schema car.schema.json   # publish a type
hypermesh catalog browse                                 # every type known here, also those of peers
hypermesh catalog info Car@<node-id>                     # a peer's type, with its schema
hypermesh asset write Car my-car.json                    # write a value of it
hypermesh asset read <asset-id>                          # read it, and hear whether it fits
```

The same from Rust: [Writing Assets with the Rust SDK](SDK.md).

## Publish a package

Put a `package.toml` into the folder:

```toml
[package]
name = "app"
version = "1.0.0"
license = "MIT"
description = "Counts things"     # optional
tags = ["counter"]                # optional

[dependencies]                    # optional
tool = "^1.0"                     # another package of yours
"lib@<node id>" = ">=2, <4"       # one of another node
```

```bash
hypermesh package publish ./app
```

- A package is **public**: whoever learns of it can read it, and a version cannot be changed or taken back. A new version needs a higher number.
- Files and folders whose name begins with a dot stay out. The reply lists them under `left_out`.
- A file that seems to hold a private key, an access token or a password in an address stops the publication, with file and line. `--allow-secrets` publishes it all the same. The check knows common kinds only; finding nothing proves nothing.
- Links are refused, so that nothing from outside the folder gets in. All files together may take 256 MB.
- What it needs must be known to your node, in versions that go together.

## Install a package

```bash
hypermesh package list                                         # what this node knows of
hypermesh package info app@<node-id>                           # every version
hypermesh package install app@<node-id>                        # into ./packages
hypermesh package install app@<node-id> --version "^1.2" --into /opt/apps
```

This finds versions of the package, and of all that it needs, that go together, fetches them from whichever peers have them, checks every file against the publisher's signed entry, and only then changes the folder:

```
packages/
  package.lock
  3fa9c2d1e07b6a48/      the first 16 characters of the publisher's node id
    app/
    tool/
```

A package finds another of the same publisher at `../<name>`, on every machine. Nothing is run on installation.

`package.lock` names the exact versions. With it, the same versions are installed again, here or on another machine:

```bash
hypermesh package install --into <folder with a package.lock>
```

| | |
|---|---|
| install again | keeps the versions in `package.lock` |
| `--update` | takes the newest versions that fit |
| no `--version` | the newest version, and later ones compatible with it (`^`) |
| two packages need versions that do not go together | refused, and the message says who wants what |
| a package folder was changed by hand | refused, nothing is touched. Move the folder away and install again |

## Whose packages

In the node's configuration (`~/.hypermesh/config.toml`):

```toml
[packages]
publishers = []                   # only of these nodes; empty: of any
blocked = ["<node id>"]           # never of these
```

It holds for what a package needs too, and is checked before anything is fetched. Restart the node after a change. The default admits any publisher, because every package is asked for with its publisher's id.

## If something does not work

- **"which this node does not know"**: connect to the publisher, or to a node that has the package. `hypermesh peer list` shows who is connected. New versions take a few seconds to arrive.
- **"needs N shards and only M could be found"**: too few of the nodes that have the files are connected.
- **"Permission denied"** where the node runs as a system service: the node itself reads and writes the folders, as the user `hypermesh`. See [Installation](INSTALL.md#as-a-service).

## Limits

A node knows about 1,500 assets of one publisher, and about 12,000 in all. A package takes one for its name and one per version for its files, so this is enough for a team, not for a large public library.

## Next steps

- [Setting Up a Private Network](PRIVATE_NETWORK.md)
- [Writing Assets with the Rust SDK](SDK.md)
- [Integration with Private Networks](PRIVATE_INTEGRATION.md)
