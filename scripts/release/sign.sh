#!/usr/bin/env bash
# Sign a drafted release and publish it. For its owner, on the machine that has the key.
#
#   scripts/release/sign.sh --new-key       make the key, once, and put its public half in install.sh
#   scripts/release/sign.sh v0.2.0-beta.1   check the draft, sign it, show it to everybody
#
# RELEASE_KEY is where the key is (~/.ssh/hypermesh-release.pem). It has a passphrase and belongs on
# no server, in no repository and in no GitHub secret. Keep a copy offline: without it, installers
# that are out there accept no new release.
set -euo pipefail

key=${RELEASE_KEY:-$HOME/.ssh/hypermesh-release.pem}
repository=${RELEASE_REPOSITORY:-hypermesh-online/hypermesh}
cd "$(dirname "$0")/../.."
die() { echo "$*" >&2; exit 1; }

signer() { sed -nz 's/.*\nSIGNER="\([^"]*\)".*/\1\n/p' scripts/install.sh; }

new_key() {
    [ ! -e "$key" ] || die "$key is there already"
    (umask 077 && openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -aes-256-cbc -out "$key")
    python3 -I - "$(openssl pkey -in "$key" -pubout)" <<'PY'
import pathlib, re, sys
installer = pathlib.Path("scripts/install.sh")
text, count = re.subn(r'(?m)^SIGNER="[^"]*"$', f'SIGNER="{sys.argv[1]}"', installer.read_text())
assert count == 1, "install.sh has no place for the key"
installer.write_text(text)
PY
    echo "The key is $key. Its public half is in scripts/install.sh: commit that."
}

sign() {
    local version=$1 archive
    signer | grep -q "END PUBLIC KEY" || die "scripts/install.sh holds no key yet: --new-key"
    draft=$(mktemp -d)
    trap 'rm -rf -- "$draft"' EXIT
    gh release download "$version" --repo "$repository" --dir "$draft"
    rm -f "$draft/SHA256SUMS.sig"
    signer > "$draft.pem"
    trap 'rm -rf -- "$draft" "$draft.pem"' EXIT

    (cd "$draft" && sha256sum --check --strict SHA256SUMS)
    [ "$(find "$draft" -type f | wc -l)" = $(($(wc -l < "$draft/SHA256SUMS") + 1)) ] || die "the draft holds a file that is not in SHA256SUMS"
    for archive in "$draft"/hypermesh-*; do
        gh attestation verify "$archive" --repo "$repository" --source-ref "refs/tags/$version" \
            --signer-workflow "$repository/.github/workflows/release.yml" >/dev/null ||
            die "$(basename "$archive") was not made by the release workflow from $version"
    done
    echo "All of it was made by the release workflow from $version, commit $(gh api "repos/$repository/commits/$version" --jq .sha)."

    read -r -p "Sign and publish HyperMesh $version? Type its version to go on: " typed
    [ "$typed" = "$version" ] || die "nothing was signed"
    openssl dgst -sha256 -sign "$key" -out "$draft/SHA256SUMS.sig" "$draft/SHA256SUMS"
    openssl dgst -sha256 -verify "$draft.pem" -signature "$draft/SHA256SUMS.sig" "$draft/SHA256SUMS" ||
        die "this is not the key that scripts/install.sh trusts"
    gh release upload "$version" --repo "$repository" --clobber "$draft/SHA256SUMS.sig"
    gh release edit "$version" --repo "$repository" --draft=false
}

case ${1:-} in
    --new-key) new_key ;;
    v*) sign "$1" ;;
    *) sed -n '4,5p' "$0" >&2; exit 2 ;;
esac
