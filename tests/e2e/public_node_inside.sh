#!/usr/bin/env bash
# Runs inside the machine that public_node.sh starts.
set -uo pipefail
source /e2e/github_inside.sh
sign ours

# An address for the name break-me, and a certbot whose certificate only this machine trusts
ip link add there type dummy && ip link set there up && ip -6 addr add 2001:db8::1/64 dev there nodad
cat > /usr/local/bin/certbot <<'CERTBOT'
#!/bin/bash
name=${!#} to=/etc/letsencrypt/live/${!#}
mkdir -p "$to"
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 2 -subj "/CN=$name" \
    -addext "subjectAltName=DNS:$name" -addext "basicConstraints=critical,CA:FALSE" \
    -keyout "$to/privkey.pem" -out "$to/fullchain.pem" 2>/dev/null
CERTBOT
cat > /usr/local/bin/gcloud <<'GCLOUD'
#!/bin/bash
printf '%s\n' "$@" > /web/asked
for one in "$@"; do case $one in --metadata-from-file=startup-script=*) cp "${one##*=}" /web/startup ;; esac; done
GCLOUD
chmod 755 /usr/local/bin/{certbot,gcloud}
cp -r /scripts /web/scripts
cp /web/install.sh /web/scripts/install.sh

check "the machine is asked for" bash /web/scripts/deploy/deploy-to-gcp.sh new trial localhost --ours
check "with no account of Google's on it" grep -qx -- --no-service-account /web/asked
check "what it starts from fits Google's limit" eval '[ $(stat -c %s /web/startup) -lt 262144 ]'
base64 -d < <(sed -n "/^base64 -d/,/^FILES/p" /web/startup | sed '1d;$d') | tar -tvz > /web/brought
check "and says nothing of the computer it comes from" eval '
    ! grep -vE "^[-d][-rwx]{9} 0/0 +[0-9]+ 2026-01-01 00:00 " /web/brought'
# As Google starts it, with next to nothing in the environment
check "it sets itself up" timeout 240 env -i PATH="$PATH" CURL_HOME=/web bash /web/startup

export HYPERMESH_SOCK=/run/hypermesh/ctl.sock
page() { curl -sSf --cacert /etc/hypermesh/certs/server.crt "https://localhost/$1"; }
node=$(hypermesh --json status | python3 -c 'import json, sys; print(json.load(sys.stdin)["node_id"])')
check "the gateway lets others in, to this node" eval 'page api/v1/bootstrap | grep -q "$node"'
check "a browser gets the page" eval 'page "" | grep -q "How to connect"'
check "the targets are up" eval 'hypermesh package info break-it | grep -q 1.0.0'
check "and their list names this machine" eval 'grep -q "Targets on localhost" /var/lib/hypermesh/blockmatrix/targets/break-it/TARGETS.md'
check "the release is there over HyperMesh" hypermesh package install hypermesh --version "=${version#v}" --into /web/release
check "and the installer takes it from there" eval '
    said=$(bash /usr/local/lib/hypermesh/install.sh --archive /web/release/*/hypermesh/hypermesh-*.tar.gz) && grep -q "signed by" <<<"$said"'
check "it looks for updates by itself" systemctl is-active --quiet hypermesh-update.timer
next_release v99.0.0 ours
check "finds one, and is the same node with it" eval '
    systemctl start hypermesh-update && cmp /usr/local/bin/hypermesh "/web/hypermesh-v99.0.0-$target/hypermesh" &&
    page api/v1/bootstrap | grep -q "$node"'
check "a second start does nothing" eval '
    before=$(systemctl show -p ActiveEnterTimestamp blockmatrix) && bash /web/startup &&
    [ "$before" = "$(systemctl show -p ActiveEnterTimestamp blockmatrix)" ]'
check "it brought nothing it leaves behind" eval '[ -z "$(ls -A /root | grep hypermesh)" ]'
check "nobody can log in with a key" eval '[ ! -e /root/.ssh/authorized_keys ] && [ -z "$(ls -A /home)" ]'
check "and it keeps its log for a week" grep -q MaxRetentionSec=7day /etc/systemd/journald.conf.d/public-node.conf
[ $failed = 0 ] || journalctl --no-pager -u blockmatrix -u gateway -u hypermesh-update | tail -60
exit $failed
