# Releases: Plans and Notes for Later

Not part of a release today: signing for macOS, the desktop and mobile shells, the port to other systems, and updates that a node makes itself. How a release is made is in [RELEASING.md](RELEASING.md).

## macOS code signing & notarization

Releases are produced unsigned by the GitHub Actions workflow. To sign
and notarize a macOS binary so users do not see "macOS cannot verify the
developer", the foundation operator runs the following one-time-per-release
flow on a macOS machine with the foundation Apple Developer ID Application
certificate installed:

```bash
# 1. Download the unsigned archive
gh release download v0.2.0 \
    --repo hypermesh-online/hypermesh \
    --pattern 'hypermesh-v0.2.0-aarch64-apple-darwin.tar.gz' \
    --pattern 'hypermesh-v0.2.0-x86_64-apple-darwin.tar.gz'

# 2. Extract, sign, re-archive
for triple in aarch64-apple-darwin x86_64-apple-darwin; do
    tar xzf "hypermesh-v0.2.0-${triple}.tar.gz"
    cd "hypermesh-v0.2.0-${triple}"

    # Sign with hardened runtime + timestamp (required for notarization)
    codesign --force --options runtime --timestamp \
        --sign "Developer ID Application: Hypermesh Foundation (TEAMID)" \
        hypermesh

    # Verify
    codesign --verify --strict --verbose=2 hypermesh
    spctl --assess --type execute --verbose hypermesh   # may fail until notarized

    cd ..
    tar czf "hypermesh-v0.2.0-${triple}.tar.gz" "hypermesh-v0.2.0-${triple}"
done

# 3. Notarize (one ZIP per arch, Apple's notary service is per-binary)
for triple in aarch64-apple-darwin x86_64-apple-darwin; do
    # notarytool wants a .zip, not .tar.gz
    cd "hypermesh-v0.2.0-${triple}"
    zip -r "../notarize-${triple}.zip" hypermesh
    cd ..

    xcrun notarytool submit "notarize-${triple}.zip" \
        --apple-id "ops@hypermesh.online" \
        --team-id "TEAMID" \
        --password "@keychain:hm-notary" \
        --wait
done

# 4. Re-upload signed archives, replacing originals
gh release upload v0.2.0 \
    --repo hypermesh-online/hypermesh \
    --clobber \
    hypermesh-v0.2.0-{aarch64,x86_64}-apple-darwin.tar.gz

# 5. The archives changed, so SHA256SUMS has to be written and signed again
#    (scripts/release/manifest.sh, scripts/release/sign.sh).
```

The notary password lives in macOS Keychain (`security add-generic-password
-s hm-notary -a ops@hypermesh.online -w <app-specific-password>`); it is
**not** stored in the repo. The Apple Developer ID certificate and notary
credentials are foundation-operator concerns; they are not wired into the
GitHub Actions workflow because that would require uploading those secrets
to GitHub, which is contrary to the offline-key model used for the
FALCON-1024 release manifest signing.

### Without code signing

If a release ships unsigned (the default from the GitHub Actions workflow),
macOS users will see "macOS cannot verify the developer" on first launch.
They can either:

```bash
# Strip the quarantine attribute set by Gatekeeper
xattr -d com.apple.quarantine /usr/local/bin/hypermesh
```

or right-click → Open in Finder, then click "Open" in the dialog (one-time
override). The `install.sh` script does not currently strip the quarantine
attribute automatically; doing so would require either elevated privileges
or running inside the user's shell context, both of which complicate the
"pipe curl to bash" UX.

## Desktop shell bundles

Phase C.3 added a Tauri 2 desktop shell under `desktop/`. The release
workflow's `desktop` matrix job builds platform bundles after the
bare-binary matrix (`needs: build`):

| Runner | Bundles produced |
|--------|------------------|
| `ubuntu-latest` | `.AppImage`, `.deb` |
| `macos-latest` (x86_64) | `.dmg`, `.app.tar.gz` |
| `macos-latest` (aarch64) | `.dmg`, `.app.tar.gz` |
| `windows-latest` | `.msi`, NSIS `.exe` |

The desktop matrix is currently `continue-on-error: true` because:

1. Tauri requires platform GUI sysdeps (libwebkit2gtk-4.1, GTK3,
   AyatanaAppIndicator on Linux; WebView2 on Windows; Xcode CLT on
   macOS). Workflow installs them on Linux automatically; the macOS
   and Windows runners ship them.
2. The desktop bundle attempts to embed the daemon binary as a Tauri
   sidecar by downloading the `hypermesh-{target}` artifact produced
   by the bare-binary `build` job. If that artifact is missing (for
   experimental targets that didn't compile), the bundle falls back
   to PATH lookup at runtime.
3. Real platform icons (`icons/*.{png,icns,ico}`) are placeholders in
   the alpha. Bundles will use Tauri's default icon until they're
   replaced — `cargo tauri icon path/to/source-1024.png` regenerates
   the full set.

To build a desktop bundle locally:

```bash
# Linux sysdeps (Debian/Ubuntu)
sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev \
    libayatana-appindicator3-dev librsvg2-dev libssl-dev

# Tooling
corepack enable && corepack prepare pnpm@9 --activate
cargo install tauri-cli --version "^2"

# Build
cd ui/frontend && pnpm install && pnpm build
cd ../../desktop && cargo tauri build
# Bundles emerge under desktop/target/release/bundle/
```

The desktop project is intentionally *not* a workspace member of
the root `Cargo.toml`. `cargo check --workspace` does not pull in Tauri
or webview deps. See `desktop/README.md` for the full developer guide.

## Mobile shell bundles

Phase C.4 added a React Native + Expo mobile shell under `mobile/`. iOS
and Android builds are produced via **Expo Application Services (EAS)**
**outside** of GitHub Actions. The Apple Developer signing cert and
Google Play upload key are operator-controlled secrets that must not
live in CI.

| Profile (`eas.json`) | Output | Distribution |
|----------------------|--------|--------------|
| `development` | iOS simulator + Android `.apk` | local devices |
| `preview` | iOS device `.ipa` (ad-hoc) + Android `.apk` | TestFlight internal / Play Console internal |
| `production` | iOS `.ipa` (App Store) + Android `.aab` (Play Store) | store submission |

### One-time operator setup

1. **Apple Developer account** ($99/yr). Get the team ID; an App Store
   Connect API key is recommended for unattended `eas submit`.
2. **Google Play Developer account** ($25 once). Create the application
   record; download the service-account JSON for `eas submit`.
3. **EAS account.** `npm install -g eas-cli && eas login`. The
   foundation EAS account owner runs every build.
4. **App identifiers.** `app.json` ships
   `online.hypermesh.app` for both `ios.bundleIdentifier` and
   `android.package`. If you fork, change both before first build —
   they cannot be rotated post-submission without a re-review.

### Cutting a mobile build

```bash
cd mobile

# Sanity
npm install
npx tsc --noEmit

# Internal-test builds for both platforms
eas build --profile preview --platform all

# Store submission builds
eas build --profile production --platform ios
eas build --profile production --platform android

# Submit (requires eas.json `submit.production` filled in)
eas submit --profile production --platform ios --latest
eas submit --profile production --platform android --latest
```

The first invocation of `eas build` for each platform runs `expo
prebuild`, which materialises the `mobile/ios/` and `mobile/android/`
folders. They are deterministic output of `app.json` + the Expo CLI, but
`mobile/.gitignore` ignores only their build products (`ios/Pods/`,
`ios/build/`, `android/build/`, `android/.gradle/` and similar), not the
folders themselves.

### What's intentionally not in CI

`release.yml` does **not** include a mobile job. Three reasons:

1. **Signing keys.** The Apple `.p8` API key and Google Play service
   account JSON would have to live in GitHub secrets. The threat model
   for those keys (loss of control of the entire app surface) does not
   match the threat model for foundation CI (loss of one release
   binary's signature).
2. **Cost.** Each EAS build consumes credits. CI on every push would
   burn credits fast.
3. **Cadence.** Mobile releases are slower than daemon releases. Apple
   review takes 24-72h; Play takes a few hours. They are tagged and
   submitted by the operator, not automated.

If a foundation operator wants to tighten this loop later, the path is:
add an opt-in `workflow_dispatch` job that runs `eas build` against an
ephemeral build profile (no signing) — sufficient to catch type errors
in CI without ever touching production credentials.

### Mobile project layout

```
mobile/
├── App.tsx                       # entry, QueryClient + RootNavigator
├── app.json                      # Expo config: ids, plugins, permissions
├── eas.json                      # build/submit profiles
├── package.json                  # @hypermesh/sdk via file:../sdk/typescript
├── tsconfig.json                 # strict
├── babel.config.js / metro.config.js / tailwind.config.js / global.css
├── src/api/client.ts             # MobileApiClient — bootstrap, connect, invoke, reauth
├── src/auth/                     # DeviceFingerprint, ChallengeSign, TokenStore
├── src/screens/                  # Connect, Dashboard, Assets, Share, Messages, DNS
├── src/navigation/               # RootNavigator (bottom-tabs + reauth bounce)
└── README.md
```

The mobile project is intentionally *not* a workspace member of
the root `Cargo.toml`. `cargo check --workspace` does not pull in Node.js,
React Native, or Expo. The TS SDK at `sdk/typescript/` is the only
in-repo dependency, consumed via `file:../sdk/typescript` in
`mobile/package.json`.

### What's deferred to C.4.5

- **FALCON-1024 keygen on device** (currently WebCrypto P-256
  placeholder). Requires UniFFI binding under `hypermesh-ffi/` exposing
  FALCON to JNI/Swift.
- **Real platform icons.** `assets/` is gitignored; replace with
  `icon.png` (1024×1024), `splash.png`, `adaptive-icon.png` before
  store submission.
- **Native folders** (`mobile/ios/`, `mobile/android/`). Generated by
  `expo prebuild` on first build. Only their build products are gitignored.

## eBPF feature gating

`hypermesh-ebpf` is a hard dependency of `blockmatrix`. As of Phase C.2,
`aya`, `aya-log`, and `libc` are gated as
`[target.'cfg(target_os = "linux")'.dependencies]` in
`hypermesh-ebpf/Cargo.toml` (`libbpf-sys` was removed altogether in commit
`29472030`). All `aya` source-level usage is
already behind `#[cfg(feature = "kernel-attach")]`, and the
`kernel-attach` feature itself only enables `libc` on Linux. The result:
the eBPF crate's userspace API surface (`HyperMeshEbpf::new()`,
`set_routing_rule`, `set_privacy_tier`, `metrics()`, etc.) compiles on
all targets, with kernel-attach functionality silently unavailable on
non-Linux (graceful degradation per the project's "full eBPF →
eBPF without AF_XDP → userspace" model).

| Target | Build status | Features included | Notes |
|--------|--------------|-------------------|-------|
| `x86_64-unknown-linux-musl`     | **stable**       | default | Primary deploy target |
| `aarch64-unknown-linux-musl`    | **stable**       | default | Raspberry Pi, ARM cloud; tested under emulation only |
| `x86_64-apple-darwin`           | **experimental** | default               | hypermesh-ebpf compiles; broader cross-platform work pending (C.2.5) |
| `aarch64-apple-darwin`          | **experimental** | default               | Same as above |
| `x86_64-pc-windows-msvc`        | **experimental** | default               | Same as above |

Experimental targets are still marked `continue-on-error: true` in the
matrix because **other** Linux-specific code in the workspace has not yet
been gated — notably:

- `blockmatrix/src/assets/proxy/nat_translation/translation.rs`
  unconditionally imports `libc::{mmap, munmap, MAP_PRIVATE, ...}` for
  NAT-translated memory mapping. Needs `cfg(unix)` gating with a Windows
  fallback (e.g. `VirtualAlloc`/`VirtualFree`).
- Various `cfg(target_os = "linux")` gates in `blockmatrix/src/container/`,
  `metrics/hardware.rs`, and `os_integration/` whose non-Linux branches
  return placeholder values rather than real platform implementations.

The follow-up sprint (**Phase C.2.5**) is the broader cross-platform port
of `blockmatrix`. Once that lands, the non-Linux entries in this matrix
flip to `stable` and `continue-on-error` is removed.

## Updates that a node makes itself

Built, and used by no node: `release.feed/v1` (`catalog/typedefs/release_feed.json`) and `ReleaseFeedSubscriber`, which checks a FALCON-1024 signature of the Foundation over the hashes of a release. `scripts/release/manifest.sh` writes the hashes in that form, `release-manifest.json`, unsigned. What is missing:

- the Foundation's FALCON-1024 key, and a setting that names it (`DaemonState.release_feed_subscriber` is `None`);
- somebody who asks for new entries: nothing calls `ReleaseFeedSubscriber::ingest`;
- somebody who acts on it. A node cannot replace its own program, because it gives up writing outside its folder when it starts. `hypermesh update` runs the installer, which looks on GitHub and checks the ECDSA signature.

What is signed is `version || 0x00 || channel || 0x00 || binary_hashes, keys sorted, no whitespace || 0x00 || issued_at as u64 little-endian seconds`.
