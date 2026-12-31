#!/usr/bin/env bash
# Install a HyperMesh node from GitHub Releases, and on Linux the gateway.
# Usage: curl -sSf https://raw.githubusercontent.com/hypermesh-online/hypermesh/main/scripts/install.sh | bash
#
# Options:
#   --version <tag>   Install specific version (default: the newest release, betas included)
#   --prefix <dir>    Install prefix (default: auto-detected)
#   --no-systemd      Skip systemd unit installation (Linux only)
#   --no-verify       Install without checking the signature
#   --target <triple> Force a specific Rust target triple
#   --archive <file>  Install this archive, with SHA256SUMS and SHA256SUMS.sig beside it, from the
#                     disk instead of downloading one
#   --update          Only if there is a newer release: install it and restart what runs. If the node
#                     then does not answer, put the old one back
#   --auto-update     Do so by itself from now on, a few times a day (systemd)
#
# It leaves itself in <prefix>/lib/hypermesh, where `hypermesh update` finds it.
set -euo pipefail

# Whose releases this installs (scripts/release/sign.sh): the root key of a HyperMesh node, and that
# node's id, by which `hypermesh trustchain verify` checks the post-quantum signature beside it.
SIGNER="-----BEGIN PUBLIC KEY-----
MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE/JGUNqBYglzWREFoetZ7ag7Ow/vt
1q+Aey9I8bJ1qa4irL7n1Jw2mOo3MF8nLwtL8BqFzCrWEWxfBNfazHKpIw==
-----END PUBLIC KEY-----"
SIGNER_NODE="581ffc2a4485904d5e234e169d05b814869a8e54680e3fb1625029fe09e61a0c"

VERSION=""
PREFIX=""
INSTALL_SYSTEMD=true
VERIFY=true
FORCE_TARGET=""
FROM_DISK=""
NAMED=false
UPDATE=false
AUTO_UPDATE=false
GITHUB_ORG="hypermesh-online"
GITHUB_REPO="hypermesh"

# Parse arguments
while [[ $# -gt 0 ]]; do
    case "$1" in
        --version)    VERSION="$2"; NAMED=true; shift 2 ;;
        --prefix)     PREFIX="$2"; shift 2 ;;
        --no-systemd) INSTALL_SYSTEMD=false; shift ;;
        --no-verify)  VERIFY=false; shift ;;
        --target)     FORCE_TARGET="$2"; shift 2 ;;
        --archive)    FROM_DISK="$2"; shift 2 ;;
        --update)     UPDATE=true; shift ;;
        --auto-update) AUTO_UPDATE=true; shift ;;
        -h|--help)
            echo "Usage: install.sh [--version <tag>] [--prefix <dir>] [--no-systemd] [--no-verify] [--target <triple>] [--archive <file>] [--update] [--auto-update]"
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

if $AUTO_UPDATE && { ! $INSTALL_SYSTEMD || [ "$(id -u)" -ne 0 ]; }; then
    echo "ERROR: --auto-update needs root and systemd." >&2
    exit 1
fi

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
if [ -n "$FROM_DISK" ]; then
    VERSION=$(basename "$FROM_DISK" "-$TARGET.tar.gz")
    VERSION=${VERSION#hypermesh-}
elif [ -z "$VERSION" ]; then
    echo "Fetching latest release..."
    # Not `releases/latest`: that one leaves out betas.
    VERSION=$(curl -sSfL "https://api.github.com/repos/$GITHUB_ORG/$GITHUB_REPO/releases?per_page=1" \
        | grep -oE '"tag_name": *"[^"]+"' | head -1 | cut -d'"' -f4) || true
    if [ -z "$VERSION" ]; then
        echo "ERROR: Could not determine the newest version. Use --version to specify." >&2
        exit 1
    fi
fi

# A signed release stays signed when it is old. An update never goes back to one.
newer() { # <version> than <version>. One with a hyphen comes before the one without
    [ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "${1/-/\~}" "${2/-/\~}" | sort -V | tail -1)" = "${1/-/\~}" ]
}
if $UPDATE; then
    present=v$("$PREFIX/bin/hypermesh" --version | cut -d' ' -f2)
    if ! newer "$VERSION" "$present"; then
        echo "HyperMesh $present is installed. There is nothing newer."
        exit 0
    fi
    if ! $NAMED && [ "$(cat "$PREFIX/lib/hypermesh/put-back" 2>/dev/null)" = "$VERSION" ]; then
        echo "HyperMesh $VERSION did not work here before. To try again, name it with --version."
        exit 0
    fi
    if [ "$(id -u)" -ne 0 ] && [ ! -w "$PREFIX/bin/hypermesh" ]; then
        echo "ERROR: $PREFIX/bin/hypermesh is not yours. Put \`sudo\` before the command." >&2
        exit 1
    fi
fi

echo "Installing HyperMesh $VERSION for $TARGET..."

ARCHIVE="hypermesh-${VERSION}-${TARGET}.tar.gz"
DOWNLOAD_URL="https://github.com/$GITHUB_ORG/$GITHUB_REPO/releases/download/$VERSION/$ARCHIVE"

TMPDIR="$(mktemp -d)"
trap 'rm -rf "$TMPDIR"' EXIT

# ---------------------------------------------------------------------------
# Get the archive
# ---------------------------------------------------------------------------
get() { # <file of the release>
    if [ -n "$FROM_DISK" ]; then
        cp "$(dirname "$FROM_DISK")/$1" "$TMPDIR/$1"
    else
        curl -sSfL "${DOWNLOAD_URL%/*}/$1" -o "$TMPDIR/$1"
    fi
}
echo "Getting ${FROM_DISK:-$DOWNLOAD_URL}..."
if ! get "$ARCHIVE"; then
    echo "ERROR: Failed to download $ARCHIVE." >&2
    echo "Check that release $VERSION includes a build for $TARGET at:" >&2
    echo "  https://github.com/$GITHUB_ORG/$GITHUB_REPO/releases/tag/$VERSION" >&2
    exit 1
fi

# ---------------------------------------------------------------------------
# Check that it is what was signed, before anything in it is touched
# ---------------------------------------------------------------------------
refuse() {
    echo "ERROR: $1" >&2
    echo "Nothing was installed. --no-verify installs it all the same." >&2
    exit 1
}
sha256() {
    if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}

verify() {
    local file expected
    command -v openssl >/dev/null 2>&1 || refuse "openssl is needed to check the signature, and is not there."
    for file in SHA256SUMS SHA256SUMS.sig; do
        get "$file" || refuse "Release $VERSION is not signed: it has no $file."
    done
    printf '%s\n' "$SIGNER" > "$TMPDIR/signer.pem"
    openssl dgst -sha256 -verify "$TMPDIR/signer.pem" -signature "$TMPDIR/SHA256SUMS.sig" "$TMPDIR/SHA256SUMS" >/dev/null 2>&1 ||
        refuse "The signature of release $VERSION is not ours."
    expected=$(awk -v archive="$ARCHIVE" '$2 == archive { print $1 }' "$TMPDIR/SHA256SUMS")
    [ "$expected" = "$(sha256 "$TMPDIR/$ARCHIVE")" ] || refuse "$ARCHIVE is not the one that was signed."
    echo "  OK $ARCHIVE is signed by the HyperMesh Foundation"
}
if $VERIFY; then
    echo "Checking the signature..."
    verify
fi

tar xzf "$TMPDIR/$ARCHIVE" -C "$TMPDIR"
STAGE_DIR="$TMPDIR/hypermesh-${VERSION}-${TARGET}"
for bin in $BINARIES; do
    if [ ! -f "$STAGE_DIR/$bin" ]; then
        echo "ERROR: $ARCHIVE holds no $bin." >&2
        exit 1
    fi
done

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

SYSTEMD_DIR="/etc/systemd/system"
UNITS="blockmatrix.service gateway.service hypermesh-update.service hypermesh-update.timer"
answers() { # Does the service's node?
    local socket=/run/hypermesh/ctl.sock
    [ -S $socket ] &&
        HYPERMESH_SOCK=$socket timeout 5 "$PREFIX/bin/hypermesh" --json status 2>/dev/null | grep -q '"uptime_secs"'
}
WAS_UP=false
if $UPDATE; then
    if answers; then WAS_UP=true; fi
    before=()
    keep() { [ ! -e "$1" ] || before+=("$1"); }
    keep "$PREFIX/lib/hypermesh/install.sh"
    for file in $BINARIES; do keep "$PREFIX/bin/$file"; done
    for file in $UNITS; do keep "$SYSTEMD_DIR/$file"; done
    tar -cPf "$TMPDIR/before.tar" "${before[@]}"
fi

$NEED_SUDO install -d "$PREFIX/bin" "$PREFIX/lib/hypermesh"
for bin in $BINARIES; do
    $NEED_SUDO install -m 755 "$STAGE_DIR/$bin" "$PREFIX/bin/$bin"
    echo "  Installed $bin"
done
$NEED_SUDO install -m 755 "$STAGE_DIR/install.sh" "$PREFIX/lib/hypermesh/install.sh"

# ---------------------------------------------------------------------------
# Linux-only: system user, dirs, settings, systemd
# ---------------------------------------------------------------------------
case "$TARGET" in
    *-linux-*)
        if [ "$(id -u)" -eq 0 ]; then
            echo "Setting up users and directories..."
            # Two, so that whoever breaks into one does not have the other's keys.
            for user in hypermesh hypermesh-gateway; do
                id -u "$user" >/dev/null 2>&1 ||
                    useradd -r -U -s /usr/sbin/nologin -d /var/lib/hypermesh "$user"
            done
            # Root's, so that neither user can put a link where root expects a folder.
            install -d -m 755 -o root -g root /var/lib/hypermesh
            install -d -o hypermesh -g hypermesh /var/lib/hypermesh/blockmatrix
            install -d -o hypermesh-gateway -g hypermesh-gateway /var/lib/hypermesh/gateway
            install -d -o hypermesh -g hypermesh /var/log/hypermesh
            install -d /etc/hypermesh
            install -d -m 750 -g hypermesh-gateway /etc/hypermesh/certs
            if [ ! -e /etc/hypermesh/gateway.toml ]; then
                install -m 644 "$STAGE_DIR/gateway.toml" /etc/hypermesh/gateway.toml
            fi
        else
            echo "Not running as root — skipping user/directory creation."
            echo "  Manually create: users hypermesh and hypermesh-gateway, /var/lib/hypermesh, /var/log/hypermesh, /etc/hypermesh"
        fi

        if $INSTALL_SYSTEMD && [ "$(id -u)" -eq 0 ] && command -v systemctl >/dev/null 2>&1; then
            echo "Installing systemd units..."
            for unit in $UNITS; do
                # The units name /usr/local; the programs may be elsewhere.
                sed "s|/usr/local|$PREFIX|g" "$STAGE_DIR/systemd/$unit" > "$SYSTEMD_DIR/$unit"
                echo "  Installed $unit"
            done
            systemctl daemon-reload
            if $AUTO_UPDATE; then
                systemctl enable --now hypermesh-update.timer
            fi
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
# An update: the new version has to prove itself
# ---------------------------------------------------------------------------
if $UPDATE && $WAS_UP; then
    echo "Restarting..."
    restart() { systemctl daemon-reload; systemctl restart blockmatrix; systemctl try-restart gateway; }
    comes_up() { # and stays up for ten seconds, within ninety
        local since=0
        for _ in $(seq 90); do
            sleep 1
            if answers; then since=$((since + 1)); else since=0; fi
            [ $since -lt 10 ] || return 0
        done
        return 1
    }
    if ! { restart && comes_up; }; then
        tar -xPf "$TMPDIR/before.tar"
        echo "$VERSION" > "$PREFIX/lib/hypermesh/put-back"
        restart || true
        echo "ERROR: The node did not answer with HyperMesh $VERSION. $present is back in its place." >&2
        exit 1
    fi
fi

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
if $UPDATE && ! $WAS_UP; then
    echo "A node that you started yourself goes on with the old version until you start it again."
fi
echo "To update: hypermesh update"
