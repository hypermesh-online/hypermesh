<!-- Copyright © 2026 Hypermesh Foundation. All rights reserved. -->

# Installing HyperMesh

The bounded packaging path below uses `scripts/install/hypermesh-install.sh`.
It requires Linux and GNU utilities, including `mv -T`, `stat -c`, `mktemp`,
and `sha256sum`; POSIX shell syntax is not a cross-platform support claim.
It installs one local artifact without starting it. The platform, service and
network reference sections later in this guide are not validated by that path;
Linux/systemd/eBPF prerequisites there are not prerequisites for this offline
packaging fixture. Startup and platform support remain unverified here.

## Prerequisites

- **OS**: Linux x86\_64 with systemd
- **Kernel**: 5.15 or later (only the optional, experimental kernel packet filter needs it)
- **Network ports** (UDP):
  - `9292` — the node; other nodes connect here
  - `8443` — the gateway, if you run one

Verify your kernel version:

```bash
uname -r
# Must be >= 5.15
```

## Private Offline Install

The installer defaults to **private** privacy. `public` is selected only through
an explicit `HYPERMESH_PRIVACY=public`; offline installation rejects public mode.
The supported offline packaging combination requires all of these explicitly:
`HYPERMESH_OFFLINE=1`, `HYPERMESH_NO_START=1`, a readable prebuilt artifact,
its expected SHA-256, and absolute install/data directories. Invalid flags,
privacy, or incomplete/conflicting inputs fail before preparation.
Each offline root is checked independently for an absolute path; colons in
otherwise valid absolute roots are allowed, not treated as separators.

### Observed local result and bounded reproduction

On 2026-11-19, independently reproduced installation used a real locally built
Linux x86_64 GNU development `hypermesh`, identical copied bytes and mode 0755.
Relocated `--help` and `--version` exited 0; version was `blockmatrix-node 1.0.0`.
No node or identity was created. This is not vendor authentication, portability
to another host, service startup, private join, proof validation or hardware evidence.

The source build used Rust 1.98.1, cached dependencies and a declared locally
resolved `Cargo.lock`. The lock file is tracked now; prepare a compatible
cache/toolchain separately, and stop if it is absent rather than bypass `--locked` or
`--offline`. This public-path recipe maps the observed package/build flags and
installer environment to caller-owned paths; the private isolation wrapper is
not reproduced, and no new build was run to author this guide. From the core
repository root on Linux x86_64 GNU with Rust 1.98.1 available. Set
`BUILD_ROOT` to an absolute, caller-owned writable SSD directory; do not use the checkout on the home/HDD for build
output. Both Cargo target and intermediate output are redirected. A fresh
private install prefix avoids replacing an existing CLI:

```sh
set -eu
umask 077
test -f Cargo.lock
: "${BUILD_ROOT:?set an absolute caller-owned writable SSD build root}"
case "$BUILD_ROOT" in /*) ;; *) echo 'BUILD_ROOT must be absolute' >&2; exit 1;; esac
mkdir -p "$BUILD_ROOT"
test -d "$BUILD_ROOT" && test -w "$BUILD_ROOT"
# Use a fresh operation directory, not shared target/install state.
operation=$(mktemp -d "$BUILD_ROOT/hypermesh-local.XXXXXXXX")
export CARGO_TARGET_DIR="$operation/target"
export CARGO_NET_OFFLINE=true CARGO_NET_RETRY=0
cargo +1.98.1 --config "build.target-dir=\"$CARGO_TARGET_DIR\"" \
  --config "build.build-dir=\"$operation/intermediates\"" \
  build --offline --locked -j6 -p hypermesh-node --bin hypermesh
artifact="$CARGO_TARGET_DIR/debug/hypermesh"
EXPECTED_SHA256=$(sha256sum < "$artifact")
EXPECTED_SHA256=${EXPECTED_SHA256%% *}
mkdir -p "$operation/prefix" "$operation/data"
HYPERMESH_PREBUILT_BINARY="$artifact" \
HYPERMESH_PREBUILT_SHA256="$EXPECTED_SHA256" \
HYPERMESH_INSTALL_DIR="$operation/prefix" \
HYPERMESH_DATA_DIR="$operation/data" \
HYPERMESH_TARGET=x86_64-unknown-linux-gnu \
HYPERMESH_PRIVACY=private HYPERMESH_OFFLINE=1 HYPERMESH_NO_START=1 \
sh scripts/install/hypermesh-install.sh
"$operation/prefix/hypermesh" --help
"$operation/prefix/hypermesh" --version
```

A digest computed from your build verifies copy integrity, not independent
publisher provenance. No-start mode does not execute the artifact: help/version
above are explicit separate checks. A failed build is not an installation result.
For an already built, reviewed artifact, the standalone invocation is:

```sh
set -eu
: "${EXPECTED_SHA256:?set the expected 64-hex SHA-256 before installing}"
umask 077
: "${INSTALL_ROOT:?set an absolute caller-owned writable parent directory}"
case "$INSTALL_ROOT" in /*) ;; *) echo 'INSTALL_ROOT must be absolute' >&2; exit 1;; esac
test -d "$INSTALL_ROOT" && test -w "$INSTALL_ROOT"
offline_prefix=$(mktemp -d "$INSTALL_ROOT/hypermesh-install.XXXXXXXX")
mkdir -p "$offline_prefix/bin" "$offline_prefix/data"
HYPERMESH_PREBUILT_BINARY=/absolute/path/to/hypermesh \
HYPERMESH_PREBUILT_SHA256="$EXPECTED_SHA256" \
HYPERMESH_INSTALL_DIR="$offline_prefix/bin" \
HYPERMESH_DATA_DIR="$offline_prefix/data" \
HYPERMESH_PRIVACY=private \
HYPERMESH_OFFLINE=1 \
HYPERMESH_NO_START=1 \
sh scripts/install/hypermesh-install.sh
```

| Environment variable | Implemented behavior |
|----------------------|----------------------|
| `HYPERMESH_PREBUILT_BINARY` | Local readable artifact; mandatory offline. Without it, the non-offline path builds with Cargo. |
| `HYPERMESH_PREBUILT_SHA256` | Mandatory 64-hex expected SHA-256 for **every** prebuilt install, including non-offline installs; rejected without an artifact. |
| `HYPERMESH_INSTALL_DIR` | Destination for `hypermesh`; default `/usr/local/bin`, but must be explicit and absolute offline. |
| `HYPERMESH_DATA_DIR` | Caller-owned state directory; default `$HOME/.blockmatrix`, but must be explicit and absolute offline. |
| `HYPERMESH_PRIVACY` | `private` by default; accepts `private`, `public`, or `anonymous`; offline requires `private`. |
| `HYPERMESH_OFFLINE` | `0` by default; accepts only `0` or `1`. `1` requires the complete offline combination above. |
| `HYPERMESH_NO_START` | `0` by default; accepts only `0` or `1`. `1` never executes the artifact, including connect/status/version. |
| `HYPERMESH_TARGET` | Non-offline build target; defaults to `x86_64-unknown-linux-musl`. |
| `HYPERMESH_STOQ_PORT`, `HYPERMESH_NETWORK_ID` | Startup parameters only; defaults `9292` and `trustnet`. |

Offline mode never builds, downloads, or executes the artifact; it does not
invoke Cargo, rustup, sudo, services, or key generation. The installer prepares
the data directory without rewriting existing identity, assets, or configuration.
It copies into private collision-safe staging on the destination filesystem,
checks the **staged bytes**, sets executable mode, then atomically renames them.
The hash is read from staged content through standard input, so backslashes
or newlines in directory names do not change the parsed digest.
Both commit and rollback use GNU `mv -fT --` (no-target-directory semantics);
unsupported utilities fail closed, with no fallback to plain `mv`. A directory
substituted at the destination is not treated as a container for the artifact
or deleted to force restoration. If it blocks restoration, the old binary's
backup is retained and its location reported for recovery.
Handled staging failures/interruption preserve the previous installed binary;
handled postreplacement failures attempt to restore it. Failed rollback is an
error with the backup location retained. SIGKILL, power loss, persistent
filesystem errors, hostile parent-directory rewrites, and an all-powerful
same-UID actor are not recovery guarantees. The deterministic destination-
directory substitution fixture verifies refusal without deleting unrelated
directory contents or node state; it does not establish general race immunity.

An expected SHA-256 verifies byte integrity, **not** authenticated release
provenance, post-quantum certificates, or Proof of State. Hermetic mock-artifact
packaging tests are not evidence of a real node, a private-network join, or
platform support. Genuine private-node end-to-end testing and authority/crypto
adapter validation remain separate gates; no one-click authentication, DNS, or
IPv6 runtime operation is established here.

## Installing a Release

There is no release to install yet: `v0.1.0-alpha` has an older archive that the
installer does not take. For a release made by `.github/workflows/release.yml`:

```bash
curl -sSfL https://raw.githubusercontent.com/hypermesh-online/hypermesh/main/scripts/install.sh | sudo bash
```

It takes the newest release, betas included (`--version v0.2.0-beta.1` for a
certain one), and checks each program against the hashes in the release before it
installs anything. A Linux archive holds:

| File | Goes to |
|------|---------|
| `hypermesh` | `/usr/local/bin/` — the node and its commands |
| `gateway` | `/usr/local/bin/` — the HTTP/3 gateway, for those who run one |
| `gateway.toml` | `/etc/hypermesh/`, unless there is one already |
| `systemd/blockmatrix.service`, `systemd/gateway.service` | `/etc/systemd/system/` |

Nothing is started. Without root, or without systemd, only the programs are
installed. The hashes show that the files are those of the release, not who made
it: releases are not signed yet.

The archive is tried by `tests/e2e/installer.sh`: installing, both units, another
node joining through the gateway, installing again over a running node.

## Configuration

Configuration files live in `/etc/hypermesh/`:

| File | Purpose |
|------|---------|
| `gateway.toml` | Gateway listen and backend addresses, TLS certificate and key paths, pool, retry and CORS settings |

The node does not read this directory: it takes `~/.hypermesh/config.toml` or `--config <path>`.

To let nodes join through this gateway, `gateway.toml` needs `node_socket` (the node beside it, `/run/hypermesh/ctl.sock` with the units in `systemd/`) and `stoq_public_endpoint` (the address other nodes reach it at). See [Joining through the gateway](PUBLIC_ENDPOINTS.md#joining-through-the-gateway).

On a service host the node's socket is `/run/hypermesh/ctl.sock`: set `HYPERMESH_SOCK` to it before using the `hypermesh` commands there, and use them as the user `hypermesh` or as root. Commands ask the running node; none opens its folder beside it.

### Files of a node that runs as a service

The files and folders named in `store`, `fetch --output`, `package publish` and `package install` are read and written by the node, not by the program you type into. With `systemd/blockmatrix.service` the node runs as the user `hypermesh`, cannot see `/home` at all, and can write only below `/var/lib/hypermesh/blockmatrix`. Put files for it where it can read them, and let it install below that folder. A node you start yourself with `hypermesh connect` has your own rights.


## Starting Services

```bash
sudo systemctl enable --now blockmatrix
sudo HYPERMESH_SOCK=/run/hypermesh/ctl.sock hypermesh status
```

`blockmatrix.service` runs the node, alone and complete: it needs no other
service. It starts it in public mode as a reflector on the network `trustnet-test`;
`sudo systemctl edit blockmatrix` changes that.

For a gateway, set `stoq_public_endpoint` in `/etc/hypermesh/gateway.toml`, put its
certificate where the file says, and start it after the node:

```bash
sudo systemctl enable --now gateway
```

The other units in the repository's `systemd/` (`trustchain-stoq`, `trustchain-http3`,
`catalog`, `ngauge`, `caesar`) belong to separate servers that no release contains and
that neither the node nor the gateway needs.

## Verifying the Installation

```bash
sudo systemctl status blockmatrix gateway
```

### Check the gateway health endpoint

```bash
curl -k --http3-only https://localhost:8443/health
```

The gateway listens on QUIC only, so curl needs HTTP/3 support and `--http3-only`; a plain HTTPS request over TCP gets no answer. The `-k` flag is required during alpha because the gateway uses self-signed TLS certificates. A response confirms the gateway is running; its `backends` object reports each internal service as `up` or `down` (the top-level `status` is always `healthy`).

### Check individual service logs

```bash
journalctl -u blockmatrix --no-pager -n 20
journalctl -u gateway --no-pager -n 20
```

## Ports and Firewall

| Port | Protocol | Service | Exposure |
|------|----------|---------|----------|
| 9292 | STOQ (QUIC, UDP) | Node | Open to the nodes it is to talk to; for a public node, to everybody |
| 8443 | HTTP/3 (QUIC, UDP) | Gateway | Public |

```bash
sudo ufw allow 9292/udp
sudo ufw allow 8443/udp   # only with a gateway
```

A `trustchain-http3-server`, if you run one from source for the gateway's TrustChain
lookups, listens on 8444. Keep that closed to the outside: it authenticates nobody, and
it can issue and revoke certificates.

## Next Steps

- [Joining the Network (Quick Start)](ONBOARDING.md) — join the public mesh in one command
- [Setting Up a Private HyperMesh Network](PRIVATE_NETWORK.md) — connect multiple devices
- [Exposing Services via Public Gateway](PUBLIC_ENDPOINTS.md) — make your node publicly accessible
- [Types and Packages in Your Network](PRIVATE_CATALOG.md)
