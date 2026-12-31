#!/usr/bin/env bash
# Pack what a release holds for one target, and write the SHA-256 of each program in it.
#
#   scripts/release/package.sh <version> <target> <folder with the programs> <output folder>
#
# Writes hypermesh-<version>-<target>.tar.gz and <target>.sha256. For Linux the archive also holds
# the gateway, its settings and the systemd units of both; elsewhere only the node.
set -euo pipefail

[ $# = 4 ] || { sed -n '4p' "$0" >&2; exit 2; }
version=$1 target=$2 programs=$(realpath "$3")
mkdir -p "$4"
out=$(realpath "$4")
cd "$(dirname "$0")/../.."

# A running node says the version in Cargo.toml, and compares releases with it.
built=$(sed -n '/^\[workspace.package\]/,/^version/s/^version = "\(.*\)"/\1/p' Cargo.toml)
[ "${version#v}" = "$built" ] || {
    echo "Cargo.toml says version $built, not ${version#v}" >&2
    exit 1
}

name=hypermesh-$version-$target
stage=$(mktemp -d "$out/.pack.XXXXXX")
trap 'rm -rf -- "$stage"' EXIT
mkdir "$stage/$name"

sha256() {
    if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}

: > "$out/$target.sha256"
moves() { # Is this Linux program loaded at another address each time, and does it need no library?
    local headers
    headers=$(readelf -hlW "$1") || return 1
    [[ $headers =~ Type:\ +DYN ]] && [[ $headers != *INTERP* ]]
}

add_program() { # <name> <key in the manifest>
    if [[ $target == *-linux-* ]] && ! moves "$programs/$1"; then
        echo "$1 is not a static program that can be loaded at any address (static-pie)" >&2
        exit 1
    fi
    install -m 755 "$programs/$1" "$stage/$name/$1"
    echo "$(sha256 "$stage/$name/$1")  $2" >> "$out/$target.sha256"
}

add_program hypermesh "$target"
install -m 755 scripts/install.sh "$stage/$name/install.sh"
install -m 644 LICENSE "$stage/$name/LICENSE"
case $target in
    *-linux-*)
        add_program gateway "gateway-$target"
        install -m 644 gateway/config/gateway.toml "$stage/$name/gateway.toml"
        mkdir "$stage/$name/systemd"
        install -m 644 systemd/blockmatrix.service systemd/gateway.service \
            systemd/hypermesh-update.service systemd/hypermesh-update.timer "$stage/$name/systemd/"
        ;;
esac

tar -C "$stage" -czf "$out/$name.tar.gz" "$name"
cat "$out/$target.sha256"
