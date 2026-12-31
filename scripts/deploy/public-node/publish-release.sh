#!/usr/bin/env bash
# Publish the installed release as the package `hypermesh` of this node, once, so that others can have
# it without GitHub. Whoever installs it trusts the signature in it, not this node.
set -euo pipefail
export HYPERMESH_SOCK=/run/hypermesh/ctl.sock

version=$(hypermesh --version | cut -d' ' -f2)
if hypermesh package info hypermesh 2>/dev/null | grep -q "\"version\": *\"$version\""; then exit 0; fi

work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
cd "$work"
get() { curl -sSfLO "https://github.com/hypermesh-online/hypermesh/releases/download/v$version/$1"; }
for file in SHA256SUMS SHA256SUMS.sig SHA256SUMS.proof; do get "$file"; done
signer=$(sed -n 's/^SIGNER_NODE="\(.*\)"$/\1/p' /usr/local/lib/hypermesh/install.sh)
hypermesh trustchain verify SHA256SUMS --by "$signer" >/dev/null
while read -r _ file; do get "$file"; done < SHA256SUMS
sha256sum --quiet --strict --check SHA256SUMS

cat > package.toml <<TOML
[package]
name = "hypermesh"
version = "$version"
license = "BUSL-1.1"
description = "The release of HyperMesh $version, as its makers signed it. To install: sudo /usr/local/lib/hypermesh/install.sh --archive <the archive for your machine>"
TOML
hypermesh package publish .
