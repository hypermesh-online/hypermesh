# Releasing HyperMesh

GitHub builds a release, and a HyperMesh node of its owner signs it. Until then it is a draft that only maintainers see. The installer takes nothing that is not signed.

## Who signs

A node makes its own root key when it first starts, and proves it its own with a state proof, signed with FALCON-1024 by the identity in its first block. Nobody stands above it. Releases are signed by one such node, which does nothing else and never goes online:

```bash
cargo build --release --locked -p hypermesh-node --bin hypermesh
HYPERMESH=$PWD/target/release/hypermesh scripts/release/sign.sh --new-signer
```

That starts the node once, in `~/.local/share/hypermesh-release`, and writes its root key and node id into `scripts/install.sh`. Commit that.

| | Signed with | Checked by |
|---|---|---|
| `SHA256SUMS.sig` | The node's root key, ECDSA P-256 | The installer, with `openssl` |
| `SHA256SUMS.proof` | The node's identity, FALCON-1024, over a state proof made for this list | `hypermesh trustchain verify SHA256SUMS --by <node id>` |

**Whoever has that folder can sign in our name.** There is no passphrase; only the file permissions and the disk's encryption protect it. Keep a copy offline, and never put it on a server, in a repository or in a GitHub secret. If it is lost, the installers that people have accept no new release. If it is stolen, make a new signer and commit it: whoever downloads the installer from then on trusts only the new one.

## Each release

1. **The version** in `Cargo.toml` (`[workspace.package]`): the archive is refused if it differs from the tag.
2. **The notes** in `docs/releases/<tag>.md`, and the changes in `CHANGELOG.md`.
3. **The tests**, on the commit to be released: `tests/e2e/run.sh`, `tests/e2e/newcomers.py`, and `tests/e2e/two_host.py` between machines.
4. **Merge** to `main`, and wait for its checks.
5. **The tag.** One with a hyphen becomes a pre-release.

   ```bash
   git tag -a v0.2.0-beta.1 -m "HyperMesh v0.2.0-beta.1" && git push origin v0.2.0-beta.1
   ```

6. **Try what GitHub built.** `.github/workflows/release.yml` makes the archives, installs the x86_64 one on a machine of its own, and leaves a draft.

   ```bash
   gh release download v0.2.0-beta.1 --dir draft
   gh attestation verify draft/hypermesh-*-x86_64-unknown-linux-musl.tar.gz --repo hypermesh-online/hypermesh
   scripts/deploy/deploy-to-gcp.sh try <machine> <its name> draft/hypermesh-v0.2.0-beta.1-x86_64-unknown-linux-musl.tar.gz
   ```

   Let it run for a day on a machine made for that, and `tests/e2e/long_run.py` with the same programs here.
7. **Sign it.** This also publishes it.

   ```bash
   HYPERMESH=$PWD/target/release/hypermesh scripts/release/sign.sh v0.2.0-beta.1
   ```

   It refuses a draft with a file that is not in the list, one that the workflow did not make from this tag, and a signer that the installer does not trust.
8. **Install it** as anybody would: [INSTALL.md](guides/INSTALL.md).

Nobody brings a release to `trust.hypermesh.online`. It looks for one every six hours, checks the signature, installs it, puts the old one back if the new one does not run, and publishes it over HyperMesh. So does everybody's machine that has `hypermesh-update.timer` on: a signed release is out of our hands within hours. One that raises `DATA_FORMAT` cannot be put back, because the older program refuses the converted data. Say so in its notes.

## The public machine

`scripts/deploy/deploy-to-gcp.sh new <machine> trust.hypermesh.online --ours` makes it ([what it does](guides/PUBLIC_ENDPOINTS.md#a-machine-that-sets-itself-up)). It gets a new identity each time and holds nothing of ours: no key, no token, no login, no address we came from. If it was broken into, delete it and make another.

To see whether everything builds without making a release: `gh workflow run release.yml --ref <branch> -f version=v0.2.0-beta.1`.

## What is in it

| Target | |
|---|---|
| `x86_64-unknown-linux-musl` | Tested |
| `aarch64-unknown-linux-musl` | Tested under emulation, not on a real machine |
| `x86_64-apple-darwin`, `aarch64-apple-darwin`, `x86_64-pc-windows-msvc` | None. `hypermesh-ebpf` compiles for Linux only. A run on a branch tries them, one on a tag does not |

An archive for Linux holds `hypermesh`, `gateway`, `gateway.toml`, the units of both and of the updates, `install.sh` and `LICENSE`. Beside the archives lie `SHA256SUMS`, its signatures `SHA256SUMS.sig` and `SHA256SUMS.proof`, and `release-manifest.json`, the same hashes for [updates from a release feed](RELEASING_LATER.md#updates-that-a-node-makes-itself), which no node follows yet.

`scripts/install.ps1` for Windows has nothing to install yet. It checks the hashes and not the signature.

## Without GitHub

```bash
cargo build --release --locked --target x86_64-unknown-linux-musl -p hypermesh-node -p gateway --bins
scripts/release/package.sh v0.2.0-beta.1 x86_64-unknown-linux-musl target/x86_64-unknown-linux-musl/release packed
tests/e2e/installer.sh packed
tests/e2e/public_node.sh packed
```

`installer.sh` needs podman. It installs the archive on a machine of its own, starts both units, joins with another node, installs again over the running one, tries archives that nobody or somebody else has signed, and updates: to a good release, a bad one, an old one and a foreign one.

## When something fails

| | |
|---|---|
| A Linux build failed | There is no draft. Repair it, delete the tag, tag again |
| The draft is wrong | `gh release delete <tag>`, then as above. Nobody has seen it |
| A published release is bad | Never replace its files. Say so in its notes, and publish the next one |
