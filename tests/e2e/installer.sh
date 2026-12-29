#!/usr/bin/env bash
# Install a packed release as a person would, on a machine of its own with systemd, and use it.
#
#   tests/e2e/installer.sh <folder with a Linux archive and its .sha256 from scripts/release/package.sh>
#
# Needs podman. The machine reaches no network: a server inside it stands in for github.com and
# api.github.com. scripts/install.sh runs as it is, but for the key it trusts: the archive is signed
# in there with one made for the test.
set -euo pipefail

[ $# = 1 ] || { sed -n '4p' "$0" >&2; exit 2; }
packed=$(realpath "$1")
here=$(cd "$(dirname "$0")" && pwd)
machine=hypermesh-installer-$$
image=${INSTALLER_IMAGE:-docker.io/library/archlinux:latest}

trap 'podman rm -f -t 2 "$machine" >/dev/null' EXIT
# SYS_ADMIN, inside the machine only: systemd needs it to confine the two units.
podman run -d --name "$machine" --network none --systemd always --cap-add SYS_ADMIN \
    --add-host github.com:127.0.0.1 --add-host api.github.com:127.0.0.1 \
    -v "$packed:/packed:ro" -v "$here/installer_inside.sh:/inside.sh:ro" \
    -v "$here/../../scripts/install.sh:/install.sh:ro" \
    "$image" /usr/lib/systemd/systemd >/dev/null
podman exec "$machine" bash /inside.sh
