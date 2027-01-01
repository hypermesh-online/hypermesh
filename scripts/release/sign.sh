#!/usr/bin/env bash
# Sign a drafted release and publish it. For its owner, on the machine that has the signing node.
#
#   scripts/release/sign.sh --new-signer    make the node that signs, once, and name it in install.sh
#   scripts/release/sign.sh v0.2.0-beta.1   check the draft, sign it, show it to everybody
#
# RELEASE_SIGNER is that node's folder (~/.local/share/hypermesh-release). The node made its root key
# when it began and proved it its own; it never goes online. Whoever has the folder can sign for us:
# it belongs on no server and in no repository. Keep a copy offline: without it, installers that are
# out there accept no new release. HYPERMESH is the program (hypermesh).
set -euo pipefail
umask 077

signer=${RELEASE_SIGNER:-$HOME/.local/share/hypermesh-release}
program=${HYPERMESH:-hypermesh}
repository=${RELEASE_REPOSITORY:-hypermesh-online/hypermesh}
cd "$(dirname "$0")/../.."
die() { echo "$*" >&2; exit 1; }

node() { HYPERMESH_SOCK=$signer/ctl.sock "$program" --json --data-dir "$signer" "$@"; }
trusted() { sed -nz "s/.*\n$1=\"\([^\"]*\)\".*/\1\n/p" scripts/install.sh; } # SIGNER or SIGNER_NODE

new_signer() {
    [ ! -e "$signer" ] || die "$signer is there already"
    mkdir -p -m 700 "$signer"
    node status >/dev/null
    scratch=$(mktemp -d)
    trap 'rm -rf -- "$scratch"' EXIT
    echo "the first thing it signs" > "$scratch/first"
    node trustchain sign "$scratch/first" > "$scratch/signed"
    python3 -I - "$scratch" "$program" <<'PY'
import json, pathlib, re, subprocess, sys
scratch = pathlib.Path(sys.argv[1])
node = json.loads((scratch / "signed").read_text())["signed_by"]
shown = subprocess.check_output([sys.argv[2], "--json", "trustchain", "verify", scratch / "first", "--by", node])
installer = pathlib.Path("scripts/install.sh")
text = installer.read_text()
for name, value in ("SIGNER", json.loads(shown)["root_key"].strip()), ("SIGNER_NODE", node):
    text, count = re.subn(rf'(?m)^{name}="[^"]*"$', f'{name}="{value}"', text)
    assert count == 1, f"install.sh has no place for {name}"
installer.write_text(text)
PY
    echo "The node $(trusted SIGNER_NODE) in $signer signs from now on. scripts/install.sh names it: commit that."
}

sign() {
    local version=$1 archive
    trusted SIGNER | grep -q "END PUBLIC KEY" || die "scripts/install.sh names no signer yet: --new-signer"
    scratch=$(mktemp -d)
    trap 'rm -rf -- "$scratch"' EXIT
    local draft=$scratch/draft list=$scratch/draft/SHA256SUMS
    gh release download "$version" --repo "$repository" --dir "$draft"
    rm -f "$list.sig" "$list.proof"

    (cd "$draft" && sha256sum --check --strict SHA256SUMS)
    [ "$(find "$draft" -type f | wc -l)" = $(($(wc -l < "$list") + 1)) ] || die "the draft holds a file that is not in SHA256SUMS"
    for archive in "$draft"/hypermesh-*; do
        gh attestation verify "$archive" --repo "$repository" --source-ref "refs/tags/$version" \
            --signer-workflow "$repository/.github/workflows/release.yml" >/dev/null ||
            die "$(basename "$archive") was not made by the release workflow from $version"
    done
    echo "All of it was made by the release workflow from $version, commit $(gh api "repos/$repository/commits/$version" --jq .sha)."

    read -r -p "Sign and publish HyperMesh $version? Type its version to go on: " typed
    [ "$typed" = "$version" ] || die "nothing was signed"
    node trustchain sign "$list" >/dev/null
    trusted SIGNER > "$scratch/signer.pem"
    openssl dgst -sha256 -verify "$scratch/signer.pem" -signature "$list.sig" "$list" ||
        die "this is not the key that scripts/install.sh trusts"
    node trustchain verify "$list" --by "$(trusted SIGNER_NODE)" >/dev/null
    gh release upload "$version" --repo "$repository" --clobber "$list.sig" "$list.proof"
    gh release edit "$version" --repo "$repository" --draft=false
}

case ${1:-} in
    --new-signer) new_signer ;;
    v*) sign "$1" ;;
    *) sed -n '4,5p' "$0" >&2; exit 2 ;;
esac
