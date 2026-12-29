#!/usr/bin/env bash
# List what a release holds: SHA256SUMS over its files, which the owner signs and the installer
# reads, and release-manifest.json, which nodes will read (catalog/typedefs/release_feed.json).
#
#   scripts/release/manifest.sh <version> <owner/repository> <folder with what was built> <output folder>
set -euo pipefail

[ $# = 4 ] || { sed -n '5p' "$0" >&2; exit 2; }
version=$1 repository=$2 built=$(realpath "$3")
mkdir -p "$4"
out=$(realpath "$4")

find "$built" \( -name 'hypermesh-*.tar.gz' -o -name 'hypermesh-*.zip' \) -exec cp -t "$out" {} +
for target in x86_64 aarch64; do
    [ -f "$out/hypermesh-$version-$target-unknown-linux-musl.tar.gz" ] || {
        echo "the archive for $target Linux is missing" >&2
        exit 1
    }
done

python3 -I - "$version" "$repository" "$built" > "$out/release-manifest.json" <<'PY'
import datetime, json, pathlib, sys

version, repository, built = sys.argv[1:]
lines = (line.split() for file in pathlib.Path(built).rglob("*.sha256") for line in file.read_text().splitlines())
channel = next((name for word, name in (("alpha", "nightly"), ("beta", "beta"), ("rc", "beta")) if word in version), "stable")
print(json.dumps({
    "version": version.removeprefix("v"),
    "channel": channel,
    "binary_hashes": {program: digest for digest, program in lines},
    "release_notes_url": f"https://github.com/{repository}/releases/tag/{version}",
    "issued_at": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "breaking_changes": False,
    "signed_by": "",
    "signature": "",
}, indent=2, sort_keys=True))
PY

cd "$out"
sha256sum -- hypermesh-* release-manifest.json > SHA256SUMS
cat SHA256SUMS
