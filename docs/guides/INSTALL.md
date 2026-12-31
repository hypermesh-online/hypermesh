<!-- Copyright © 2026 Hypermesh Foundation. All rights reserved. -->

# Installing HyperMesh

For 64-bit Linux on x86 or ARM. The programs are static: they need no library and no particular distribution. There is nothing for Windows and macOS yet.

## With the installer

```bash
curl -sSfL https://raw.githubusercontent.com/hypermesh-online/hypermesh/main/scripts/install.sh | sudo bash
```

It takes the newest release, betas included. Before it unpacks anything it checks that the release carries the Foundation's signature and that the archive is the one that was signed; otherwise it installs nothing. It starts nothing either.

| Option | |
|---|---|
| `--version v0.2.0-beta.1` | A certain release |
| `--prefix <folder>` | Somewhere else than `/usr/local/bin` |
| `--no-systemd` | Only the programs |
| `--archive <file>` | An archive you already have, with `SHA256SUMS` and `SHA256SUMS.sig` beside it |
| `--auto-update` | Update by itself from now on: see [below](#updating) |

With options: `curl ... | sudo bash -s -- --version v0.2.0-beta.1`.

| In the archive | Goes to |
|---|---|
| `hypermesh` | `/usr/local/bin/`: the node, and every command |
| `gateway` | `/usr/local/bin/`: for those who [run one](PUBLIC_ENDPOINTS.md) |
| `gateway.toml` | `/etc/hypermesh/`, unless there is one |
| `install.sh` | `/usr/local/lib/hypermesh/`, for updates |
| `systemd/*` | `/etc/systemd/system/`: `blockmatrix` (the node), `gateway`, and `hypermesh-update` |

Without root, or without systemd, only the programs are installed.

## Updating

```bash
sudo hypermesh update
```

If there is a newer release, and it carries the Foundation's signature, this installs it and restarts the service. It never goes back to an older one. If the new node does not come up and stay up, the old programs are put back. Your data and settings stay. A node that you started yourself goes on with the old version until you start it again.

To have the machine look for updates a few times a day and install them:

```bash
sudo systemctl enable --now hypermesh-update.timer
```

## Without GitHub

`trust.hypermesh.online` publishes each release over HyperMesh too. With a node that runs, you get it from whichever peers have it:

```bash
publisher=$(curl -s https://trust.hypermesh.online/api/v1/bootstrap | grep -oE '[0-9a-f]{64}')
hypermesh package info hypermesh@$publisher                 # which versions there are
hypermesh package install hypermesh@$publisher --version "=0.2.0-beta.1" --into release
sudo /usr/local/lib/hypermesh/install.sh --archive release/*/hypermesh/hypermesh-*-$(uname -m)-*.tar.gz
```

It does not matter who passed it on: the installer that you have already checks the same signature.

## Checking a release by hand

A release has a list of its files, `SHA256SUMS`, and our signature of that list. The key is in [`scripts/install.sh`](../../scripts/install.sh), after `SIGNER=`; put it into `signer.pem`.

```bash
openssl dgst -sha256 -verify signer.pem -signature SHA256SUMS.sig SHA256SUMS
sha256sum --check --ignore-missing SHA256SUMS
```

Once you have a node, it can check the same list by the FALCON-1024 signature of the node that signed it. That node's id is in the same script, after `SIGNER_NODE=`, and `SHA256SUMS.proof` has to lie beside the list:

```bash
hypermesh trustchain verify SHA256SUMS --by <node id>
```

GitHub also records which commit and which workflow made each archive:

```bash
gh attestation verify hypermesh-*.tar.gz --repo hypermesh-online/hypermesh
```

## As a service

The node then starts with the machine and runs without a terminal:

```bash
echo HYPERMESH_GATEWAY=trust.hypermesh.online:8443 | sudo tee /etc/hypermesh/node.env
sudo systemctl enable --now blockmatrix
sudo hypermesh status
```

It is a public node on the network `mesh` that also tells its peers of each other's assets and passes the pieces of them on (`--reflector`), which uses your line. Without the first line it connects to nobody by itself.

- Put `sudo` before every command: the node belongs to the user `hypermesh`, and answers only that user and root. It is another node than one you started yourself before; a command asks yours while it runs, and otherwise the service.
- Its settings are in a file of its own: `sudo hypermesh --config /var/lib/hypermesh/.hypermesh/config.toml config set lend.storage 25%`, then `sudo systemctl restart blockmatrix`.
- `journalctl -u blockmatrix` is its log.

## What the node may do on your machine

Whoever breaks into a node could do what it can do. So a running node gives up what it does not need, before it talks to anybody: it reads none of your files, writes only in its own folder, starts no program, and opens no TCP connection, the way to most of what else runs on your machine and in your home. It keeps UDP, which it speaks with other nodes. When you store a file or fetch one, the command opens it, not the node.

Linux holds the node to that, with a kernel of 6.2 or later that has Landlock switched on, as the usual distributions do. At its start the node says if it could not. Then, and on a Mac, run it under a user of its own.

As a service it has one already, and so has the gateway: neither can read the other's keys.

## From source

Rust (stable), clang, lld and pkg-config: `sudo apt install clang lld pkg-config`, `sudo dnf install clang lld pkg-config` or `sudo pacman -S clang lld pkgconf`.

```bash
git clone https://github.com/hypermesh-online/hypermesh.git && cd hypermesh
cargo build --release --locked -p hypermesh-node -p gateway --bins
```

The programs are then in `target/release/`. For static ones: `rustup target add x86_64-unknown-linux-musl`, and `--target x86_64-unknown-linux-musl`.

## Without a network

`scripts/install.sh --archive` needs no network. To install one program that you built or were given, and whose hash you know, `scripts/install/hypermesh-install.sh` copies it, checks the copy and puts it in place in one step; if anything fails, the old one stays:

```bash
HYPERMESH_PREBUILT_BINARY=/path/to/hypermesh HYPERMESH_PREBUILT_SHA256=<its hash> \
HYPERMESH_INSTALL_DIR=/opt/hypermesh/bin HYPERMESH_DATA_DIR=/opt/hypermesh/data \
HYPERMESH_OFFLINE=1 HYPERMESH_NO_START=1 HYPERMESH_PRIVACY=private \
sh scripts/install/hypermesh-install.sh
```

## Removing it

```bash
sudo systemctl disable --now blockmatrix gateway
sudo rm /usr/local/bin/hypermesh /usr/local/bin/gateway /etc/systemd/system/blockmatrix.service /etc/systemd/system/gateway.service
```

This leaves your node, in case you come back. To delete it as well, with everything stored in it, run `hypermesh destroy` first. A service's node is in `/var/lib/hypermesh`, and `/etc/hypermesh` has its settings. The users `hypermesh` and `hypermesh-gateway` stay too.

## Next

- [How to connect](ONBOARDING.md)
- [A network of your own](PRIVATE_NETWORK.md)
- [Running a public node](PUBLIC_ENDPOINTS.md)
