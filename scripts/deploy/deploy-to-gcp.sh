#!/usr/bin/env bash
# Make a public node with its gateway on Google Cloud.
#
#   scripts/deploy/deploy-to-gcp.sh new <machine> <its name in the DNS> [--ours]
#   scripts/deploy/deploy-to-gcp.sh try <machine> <its name in the DNS> <archive> [--ours]
#
# new: create a machine that sets itself up. It fetches the newest signed release, makes its own
#      identity, gets its own certificate, and updates itself from then on. Nobody logs in, no secret
#      goes there, and it learns nothing about who made it. ADDRESS and ADDRESS6 name reserved
#      addresses for it to have; without them, point the name to the new ones.
# try: put a build that is not released, from scripts/release/package.sh, on a machine that is there.
#      This logs in, as DEPLOY_USER (operator), through Google's tunnel, so that the machine sees
#      neither our address nor our name.
#
# --ours is for trust.hypermesh.online alone (scripts/deploy/public-node/setup.sh).
#
# Google's account, project and zone are those of gcloud, or of CLOUDSDK_CORE_ACCOUNT,
# CLOUDSDK_CORE_PROJECT and CLOUDSDK_COMPUTE_ZONE. Open to machines with the tag hypermesh-node have to
# be tcp 80 (certificate) and 443 (page), udp 8443 (gateway) and 9292 (node), over IPv4 and IPv6; and
# for "try" tcp 22 from 35.235.240.0/20, Google's tunnel, and from nowhere else.
#
# The machine is attacked all day. If it was broken into, take it down and make another.
set -euo pipefail

usage() { sed -n '4,5p' "$0" >&2; exit 2; }
[ $# -ge 3 ] || usage
what=$1 machine=$2 name=$3
shift 3
[[ $name =~ ^[a-z0-9.-]+$ ]] || usage
here=$(cd "$(dirname "$0")" && pwd)

files() { # what setup.sh needs, with nothing in it about the computer it comes from
    tar --owner=0 --group=0 --numeric-owner --mtime='2026-01-01 00:00Z' -c -C "$here/public-node" . -C "$here/.." install.sh "$@" |
        gzip -n
}

case $what in
new)
    [ $# = 0 ] || [ "$*" = --ours ] || usage
    interface=stack-type=IPV4_IPV6,network-tier=STANDARD,ipv6-network-tier=PREMIUM
    interface+=${ADDRESS:+,address=$ADDRESS}
    interface+=${ADDRESS6:+,external-ipv6-address=$ADDRESS6,external-ipv6-prefix-length=96}
    script=$(mktemp)
    trap 'rm -- "$script"' EXIT
    cat > "$script" <<SCRIPT
#!/bin/bash
# Google runs this at every start.
set -e
[ ! -e /etc/hypermesh/public-node ] || exit 0
dir=\$(mktemp -d /root/hypermesh-XXXXXX)
base64 -d <<'FILES' | tar -xz -C "\$dir"
$(files | base64)
FILES
exec bash "\$dir/setup.sh" $name $*
SCRIPT
    gcloud compute instances create "$machine" --machine-type=e2-small \
        --image-project=debian-cloud --image-family=debian-13 --boot-disk-size=20GB \
        --network-interface="$interface" --tags=hypermesh-node \
        --no-service-account --no-scopes --metadata=block-project-ssh-keys=TRUE \
        --shielded-secure-boot --shielded-vtpm --shielded-integrity-monitoring \
        --metadata-from-file=startup-script="$script"
    echo "It needs a few minutes. Then: curl https://$name/health"
    ;;
try)
    [ $# -ge 1 ] || usage
    archive=$(realpath "$1")
    shift
    [ $# = 0 ] || [ "$*" = --ours ] || usage
    key=${DEPLOY_KEY:-$HOME/.ssh/hypermesh_operator}
    # One of its own: gcloud would write this computer's name into the key.
    [ -e "$key" ] || ssh-keygen -q -t ed25519 -N '' -C operator -f "$key"
    # shellcheck disable=SC2016 # $dir is the machine's
    files -C "$(dirname "$archive")" "$(basename "$archive")" |
        gcloud compute ssh "${DEPLOY_USER:-operator}@$machine" --tunnel-through-iap --ssh-key-file="$key" \
            --command='dir=$(sudo mktemp -d /root/hypermesh-XXXXXX) && sudo tar -xzC "$dir" && sudo bash "$dir/setup.sh" '"$name $*"
    ;;
*) usage ;;
esac
