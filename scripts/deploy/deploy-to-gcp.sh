#!/usr/bin/env bash
# Make a machine a public node with its gateway, or bring one up to date.
#
#   scripts/deploy/deploy-to-gcp.sh trust.hypermesh.online            the newest signed release
#   scripts/deploy/deploy-to-gcp.sh trust.hypermesh.online <archive>  one from scripts/release/package.sh
#
# The machine is a fresh Debian with nothing else on it: it is attacked all day, so it holds no
# cloud account, no key and no token of ours. If it was broken into, take it down and make another.
# Open to it: tcp 22, 80 (certificate), 443 (page); udp 8443 (gateway), 9292 (node).
#
# DEPLOY_USER and DEPLOY_KEY say how to log in (persist, ~/.ssh/hypermesh_deploy).
set -euo pipefail

[ $# = 1 ] || [ $# = 2 ] || { sed -n '4,5p' "$0" >&2; exit 2; }
login=(ssh -i "${DEPLOY_KEY:-$HOME/.ssh/hypermesh_deploy}" -o ConnectTimeout=10
    -o StrictHostKeyChecking=accept-new "${DEPLOY_USER:-persist}@$1")
here=$(cd "$(dirname "$0")" && pwd)

files=(-C "$here/public-node" . -C "$here/.." install.sh)
if [ $# = 2 ]; then
    archive=$(realpath "$2")
    files+=(-C "$(dirname "$archive")" "$(basename "$archive")")
fi
# shellcheck disable=SC2016 # $dir is the machine's
tar --owner=0 --group=0 -cz "${files[@]}" | "${login[@]}" \
    'dir=$(sudo mktemp -d /root/hypermesh-XXXXXX) && sudo tar -xzC "$dir" && sudo bash "$dir/setup.sh"' "$1"

echo "== From here"
curl -sSf -m 15 "https://$1/health"
echo
