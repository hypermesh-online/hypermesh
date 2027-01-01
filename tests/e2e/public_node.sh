#!/usr/bin/env bash
# A fresh Debian machine makes itself a public node, as scripts/deploy/deploy-to-gcp.sh has Google make
# one, with nobody logging in.
#
#   tests/e2e/public_node.sh <folder with a Linux archive, as for installer.sh>
#
# Needs podman, and the network for Debian's packages. Three things in there are not the real ones:
# github.com, `gcloud`, which only keeps what it was given, and `certbot`, which signs by itself.
set -euo pipefail

[ $# = 1 ] || { sed -n '5p' "$0" >&2; exit 2; }
packed=$(realpath "$1")
here=$(cd "$(dirname "$0")" && pwd)
machine=hypermesh-public-node-$$

podman build -q -t localhost/hypermesh-debian - >/dev/null <<'IMAGE'
FROM docker.io/library/debian:13
RUN apt-get update -qq && apt-get install -y -qq systemd systemd-sysv dbus ca-certificates curl openssl python3 iproute2 >/dev/null
CMD ["/lib/systemd/systemd"]
IMAGE
trap 'podman rm -f -t 2 "$machine" >/dev/null' EXIT
podman run -d --name "$machine" --systemd always --cap-add SYS_ADMIN,NET_ADMIN \
    -v "$packed:/packed:ro" -v "$here:/e2e:ro" -v "$here/../../scripts:/scripts:ro" \
    localhost/hypermesh-debian >/dev/null
podman exec "$machine" bash /e2e/public_node_inside.sh
