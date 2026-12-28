#!/usr/bin/env bash
# Install a HyperMesh node from GitHub Releases, and on Linux the gateway.
# Usage: curl -sSf https://raw.githubusercontent.com/hypermesh-online/hypermesh/main/scripts/install.sh | bash
#
# Options:
#   --version <tag>   Install specific version (default: the newest release, betas included)
#   --prefix <dir>    Install prefix (default: auto-detected)
#   --no-systemd      Skip systemd unit installation (Linux only)
#   --no-verify       Skip SHA-256 verification against release-manifest.json
#   --target <triple> Force a specific Rust target triple
#
# To update, run it again. `hypermesh update` needs the foundation's signed
# release feed, which no node follows yet.
set -euo pipefail

VERSION=""
PREFIX=""
INSTALL_SYSTEMD=true
VERIFY=true
FORCE_TARGET=""
GITHUB_ORG="hypermesh-online"
GITHUB_REPO="hypermesh"

# Parse arguments
while [[ $# -gt 0 ]]; do
    case "$1" in
        --version)    VERSION="$2"; shift 2 ;;
        --prefix)     PREFIX="$2"; shift 2 ;;
        --no-systemd) INSTALL_SYSTEMD=false; shift ;;
        --no-verify)  VERIFY=false; shift ;;
        --target)     FORCE_TARGET="$2"; shift 2 ;;
        -h|--help)
            echo "Usage: install.sh [--version <tag>] [--prefix <dir>] [--no-systemd] [--no-verify] [--target <triple>]"
            exit 0 ;;
        *) echo "Unknown option: $1"; exit 1 ;;
    esac
done

# ---------------------------------------------------------------------------
# Detect target triple (Rust convention)
# ---------------------------------------------------------------------------
detect_target() {
    local arch os triple
    arch="$(uname -m)"
    os="$(uname -s)"

    case "$arch" in
        x86_64|amd64)         arch="x86_64" ;;
        aarch64|arm64)        arch="aarch64" ;;
        *)
            echo "ERROR: Unsupported architecture: $arch" >&2
            echo "Supported: x86_64, aarch64" >&2
            exit 1
            ;;
    esac

    case "$os" in
        Linux)
            # Default to musl for portable static binary
            triple="${arch}-unknown-linux-musl"
            ;;
        Darwin)
            triple="${arch}-apple-darwin"
            ;;
        MINGW*|MSYS*|CYGWIN*)
            echo "ERROR: Windows install via bash is not supported." >&2
            echo "Use PowerShell instead:" >&2
            echo "  iwr -useb https://raw.githubusercontent.com/$GITHUB_ORG/$GITHUB_REPO/main/scripts/install.ps1 | iex" >&2
            echo "or download hypermesh-<version>-x86_64-pc-windows-msvc.zip from:" >&2
            echo "  https://github.com/$GITHUB_ORG/$GITHUB_REPO/releases" >&2
            echo "and extract hypermesh.exe to a directory on your PATH." >&2
            exit 1
            ;;
        *)
            echo "ERROR: Unsupported OS: $os" >&2
            exit 1
            ;;
    esac
    echo "$triple"
}

if [ -n "$FORCE_TARGET" ]; then
    TARGET="$FORCE_TARGET"
else
    TARGET="$(detect_target)"
fi

case "$TARGET" in
    *-linux-*) BINARIES="hypermesh gateway" ;;
    *)         BINARIES="hypermesh" ;;
esac

# Pick a sensible default prefix per platform
if [ -z "$PREFIX" ]; then
    case "$TARGET" in
        aarch64-apple-darwin)
            # Apple Silicon Homebrew default
            if [ -d "/opt/homebrew" ]; then
                PREFIX="/opt/homebrew"
            else
                PREFIX="/usr/local"
            fi
            ;;
        *)
            PREFIX="/usr/local"
            ;;
    esac
fi

# ---------------------------------------------------------------------------
# Determine version
# ---------------------------------------------------------------------------
if [ -z "$VERSION" ]; then
    echo "Fetching latest release..."
    # Not `releases/latest`: that one leaves out betas.
    VERSION=$(curl -sSfL "https://api.github.com/repos/$GITHUB_ORG/$GITHUB_REPO/releases?per_page=1" \
        | grep -oE '"tag_name": *"[^"]+"' | head -1 | cut -d'"' -f4) || true
    if [ -z "$VERSION" ]; then
        echo "ERROR: Could not determine the newest version. Use --version to specify." >&2
        exit 1
    fi
fi

echo "Installing HyperMesh $VERSION for $TARGET..."

ARCHIVE="hypermesh-${VERSION}-${TARGET}.tar.gz"
DOWNLOAD_URL="https://github.com/$GITHUB_ORG/$GITHUB_REPO/releases/download/$VERSION/$ARCHIVE"
MANIFEST_URL="https://github.com/$GITHUB_ORG/$GITHUB_REPO/releases/download/$VERSION/release-manifest.json"

TMPDIR="$(mktemp -d)"
trap 'rm -rf "$TMPDIR"' EXIT

# ---------------------------------------------------------------------------
# Download archive
# ---------------------------------------------------------------------------
echo "Downloading $DOWNLOAD_URL..."
if ! curl -sSfL "$DOWNLOAD_URL" -o "$TMPDIR/$ARCHIVE"; then
    echo "ERROR: Failed to download $ARCHIVE." >&2
    echo "Check that release $VERSION includes a build for $TARGET at:" >&2
    echo "  https://github.com/$GITHUB_ORG/$GITHUB_REPO/releases/tag/$VERSION" >&2
    exit 1
fi

tar xzf "$TMPDIR/$ARCHIVE" -C "$TMPDIR"
STAGE_DIR="$TMPDIR/hypermesh-${VERSION}-${TARGET}"

# ---------------------------------------------------------------------------
# SHA-256 verification against release-manifest.json
# ---------------------------------------------------------------------------
sha256() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}

# The manifest lies beside the archive, so this finds a damaged or mixed-up
# archive, not a dishonest publisher: that takes the foundation's signature,
# which this script does not check.
verify() { # <program>
    local key="$TARGET" expected actual
    [ "$1" = hypermesh ] || key="$1-$TARGET"
    expected=$(grep -oE "\"$key\": *\"[0-9a-f]{64}\"" "$TMPDIR/release-manifest.json" | grep -oE '[0-9a-f]{64}' | head -1) || true
    actual=$(sha256 "$STAGE_DIR/$1")
    if [ -z "$expected" ]; then
        echo "ERROR: release-manifest.json has no hash for $key. Use --no-verify to install all the same." >&2
        exit 1
    elif [ "$expected" != "$actual" ]; then
        echo "ERROR: SHA-256 mismatch for $1 ($TARGET):" >&2
        echo "  expected: $expected" >&2
        echo "  actual:   $actual" >&2
        exit 1
    fi
    echo "  OK $1 ($actual)"
}

for bin in $BINARIES; do
    if [ ! -f "$STAGE_DIR/$bin" ]; then
        echo "ERROR: $ARCHIVE holds no $bin." >&2
        exit 1
    fi
done
if $VERIFY; then
    echo "Verifying SHA-256 against release-manifest.json..."
    if ! curl -sSfL "$MANIFEST_URL" -o "$TMPDIR/release-manifest.json"; then
        echo "ERROR: Release $VERSION has no release-manifest.json. Use --no-verify to install all the same." >&2
        exit 1
    fi
    for bin in $BINARIES; do verify "$bin"; done
fi

# ---------------------------------------------------------------------------
# Install binaries
# ---------------------------------------------------------------------------
echo "Installing binaries to $PREFIX/bin/..."
NEED_SUDO=""
if [ ! -w "$PREFIX/bin" ] 2>/dev/null && [ "$(id -u)" -ne 0 ]; then
    if command -v sudo >/dev/null 2>&1; then
        NEED_SUDO="sudo"
        echo "  ($PREFIX/bin not writable — using sudo)"
    fi
fi

$NEED_SUDO install -d "$PREFIX/bin"
for bin in $BINARIES; do
    $NEED_SUDO install -m 755 "$STAGE_DIR/$bin" "$PREFIX/bin/$bin"
    echo "  Installed $bin"
done

# ---------------------------------------------------------------------------
# Linux-only: system user, dirs, settings, systemd
# ---------------------------------------------------------------------------
case "$TARGET" in
    *-linux-*)
        if [ "$(id -u)" -eq 0 ]; then
            echo "Setting up hypermesh user and directories..."
            id -u hypermesh >/dev/null 2>&1 || \
                useradd -r -s /usr/sbin/nologin -d /var/lib/hypermesh hypermesh
            install -d -o hypermesh -g hypermesh /var/lib/hypermesh/{blockmatrix,gateway}
            install -d -o hypermesh -g hypermesh /var/log/hypermesh
            install -d -o hypermesh -g hypermesh /etc/hypermesh/certs
            if [ ! -e /etc/hypermesh/gateway.toml ]; then
                install -m 644 "$STAGE_DIR/gateway.toml" /etc/hypermesh/gateway.toml
            fi
        else
            echo "Not running as root — skipping user/directory creation."
            echo "  Manually create: hypermesh user, /var/lib/hypermesh, /var/log/hypermesh, /etc/hypermesh"
        fi

        if $INSTALL_SYSTEMD && [ "$(id -u)" -eq 0 ] && command -v systemctl >/dev/null 2>&1; then
            echo "Installing systemd units..."
            SYSTEMD_DIR="/etc/systemd/system"
            for unit in blockmatrix.service gateway.service; do
                # The units name /usr/local; the programs may be elsewhere.
                sed "s|/usr/local/bin/|$PREFIX/bin/|" "$STAGE_DIR/systemd/$unit" > "$SYSTEMD_DIR/$unit"
                echo "  Installed $unit"
            done
            systemctl daemon-reload
            echo
            echo "Start the node, a public one, with:"
            echo "  systemctl enable --now blockmatrix"
            echo "To let other nodes join through this machine, set stoq_public_endpoint in"
            echo "/etc/hypermesh/gateway.toml, put a certificate and its key in"
            echo "/etc/hypermesh/certs/server.crt and server.key, and then:"
            echo "  systemctl enable --now gateway"
        elif ! $INSTALL_SYSTEMD; then
            echo "Skipping systemd installation (--no-systemd)."
        fi
        ;;
    *-darwin)
        echo "macOS install complete. To run as a launchd service, create a"
        echo "  ~/Library/LaunchAgents/online.hypermesh.node.plist invoking:"
        echo "    $PREFIX/bin/hypermesh"
        ;;
esac

# ---------------------------------------------------------------------------
# Done
# ---------------------------------------------------------------------------
echo
echo "=== HyperMesh $VERSION installed for $TARGET ==="
echo "Binary:   $PREFIX/bin/hypermesh"
case "$TARGET" in
    *-linux-*)
        echo "Config:   /etc/hypermesh/"
        echo "Data:     /var/lib/hypermesh/"
        echo "Logs:     /var/log/hypermesh/"
        ;;
esac
echo
echo "To update, run this installer again."
