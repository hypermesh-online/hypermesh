# Releasing HyperMesh

GitHub builds a release, and its owner signs it. Until then it is a draft that only maintainers see. The installer takes nothing that is not signed.

## Once: the key

On your own machine, in your own terminal:

```bash
scripts/release/sign.sh --new-key
```

It asks for a passphrase, writes the key to `~/.ssh/hypermesh-release.pem`, and puts its public half into `scripts/install.sh`. Commit that. Keep a copy of the key offline, and never on a server, in a repository or in a GitHub secret. If it is lost, the installers that people have accept no new release. If it is stolen, make a new one and commit it: whoever downloads the installer from then on trusts only the new one.

## Each release

1. **The version** in `Cargo.toml` (`[workspace.package]`): the archive is refused if it differs from the tag.
2. **The notes** in `docs/releases/<tag>.md`, and the changes in `CHANGELOG.md`.
3. **The tests**, on the commit to be released: `tests/e2e/run.sh`, and `tests/e2e/two_host.py` between machines.
4. **Merge** to `main`, and wait for its checks.
5. **The tag.** One with a hyphen becomes a pre-release.

   ```bash
   git tag -a v0.2.0-beta.1 -m "HyperMesh v0.2.0-beta.1" && git push origin v0.2.0-beta.1
   ```

6. **Try what GitHub built.** `.github/workflows/release.yml` makes the archives, installs the x86_64 one on a machine of its own, and leaves a draft.

   ```bash
   gh release download v0.2.0-beta.1 --dir draft
   gh attestation verify draft/hypermesh-*-x86_64-unknown-linux-musl.tar.gz --repo hypermesh-online/hypermesh
   scripts/deploy/deploy-to-gcp.sh trust.hypermesh.online draft/hypermesh-v0.2.0-beta.1-x86_64-unknown-linux-musl.tar.gz
   ```

   Let it run there for a day, and `tests/e2e/long_run.py` with the same programs here.
7. **Sign it.** This also publishes it.

   ```bash
   scripts/release/sign.sh v0.2.0-beta.1
   ```

   It refuses a draft with a file that is not in the list, one that the workflow did not make from this tag, and a key that the installer does not trust.
8. **Install it** as anybody would: [INSTALL.md](guides/INSTALL.md).

To see whether everything builds without making a release, start the workflow by hand on a branch.

## What is in it

| Target | |
|---|---|
| `x86_64-unknown-linux-musl` | Tested |
| `aarch64-unknown-linux-musl` | Tested under emulation, not on a real machine |
| `x86_64-apple-darwin`, `aarch64-apple-darwin`, `x86_64-pc-windows-msvc` | May fail without holding up the release. Nobody has tried them |

An archive for Linux holds `hypermesh`, `gateway`, `gateway.toml`, the units of both, `install.sh` and `LICENSE`; the others only the node. Beside the archives lie `SHA256SUMS`, its signature `SHA256SUMS.sig`, and `release-manifest.json`, the same hashes for [updates that a node makes itself](RELEASING_LATER.md#updates-that-a-node-makes-itself), which none does yet.

`scripts/install.ps1` for Windows checks the hashes and not the signature.

## Without GitHub

```bash
cargo build --release --locked --target x86_64-unknown-linux-musl -p hypermesh-node -p gateway --bins
scripts/release/package.sh v0.2.0-beta.1 x86_64-unknown-linux-musl target/x86_64-unknown-linux-musl/release packed
tests/e2e/installer.sh packed
```

`installer.sh` needs podman. It installs the archive on a machine of its own, starts both units, joins with another node, installs again over the running one, and tries archives that nobody or somebody else has signed.

## When something fails

| | |
|---|---|
| A Linux build failed | There is no draft. Repair it, delete the tag, tag again |
| The draft is wrong | `gh release delete <tag>`, then as above. Nobody has seen it |
| A published release is bad | Never replace its files. Say so in its notes, and publish the next one |
