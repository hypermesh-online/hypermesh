#!/usr/bin/env bash
# Runs inside the machine that installer.sh starts.
set -uo pipefail
failed=0
check() { # <what> <command...>
    local what=$1 said
    shift
    if said=$("$@" 2>&1); then echo "PASS  $what"; else echo "FAIL  $what -- ${said: -400}"; failed=1; fi
}
refused() { ! "$@"; }
within() { # <seconds> <command...>
    local end=$((SECONDS + $1))
    shift
    until "$@"; do [ $SECONDS -lt $end ] || return 1; sleep 0.3; done
}

[ -f /packed/hypermesh-*-linux-musl.tar.gz ] || { echo "there is no archive to try" >&2; exit 2; }
archive=$(basename /packed/hypermesh-*-linux-musl.tar.gz)
target=$(uname -m)-unknown-linux-musl
version=${archive#hypermesh-}
version=${version%-"$target".tar.gz}
export HYPERMESH_SOCK=/run/hypermesh/ctl.sock CURL_CA_BUNDLE=/web/github.pem

# What GitHub would answer
releases=/web/hypermesh-online/hypermesh/releases/download/$version
api=/web/repos/hypermesh-online/hypermesh
mkdir -p "$releases" "$api"
cp "/packed/$archive" "$releases/"
manifest() { # <hash of the gateway>
    local node
    node=$(grep "  $target$" "/packed/$target.sha256" | cut -d' ' -f1)
    printf '{\n  "binary_hashes": {\n    "gateway-%s": "%s",\n    "%s": "%s"\n  }\n}\n' "$target" "$1" "$target" "$node"
}
manifest "$(grep "  gateway-$target$" "/packed/$target.sha256" | cut -d' ' -f1)" > "$releases/release-manifest.json"
printf '[{"url": "x", "tag_name": "%s", "prerelease": true}]' "$version" > "$api/releases?per_page=1"
certificate() { # <file without ending> <names>
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 2 -subj "/CN=test" \
        -addext "subjectAltName=$2" -addext "basicConstraints=critical,CA:FALSE" -keyout "$1.key" -out "$1.pem" 2>/dev/null
}
certificate /web/github "DNS:github.com,DNS:api.github.com"
(cd /web && exec openssl s_server -quiet -accept 443 -cert github.pem -key github.key -WWW) >/dev/null 2>&1 &
within 10 curl -s -o /dev/null "https://api.github.com/repos/hypermesh-online/hypermesh/releases?per_page=1"
within 30 systemctl is-system-running --quiet

install_it() { bash < /install.sh; }
node_id() { hypermesh --json status | grep -oE '"node_id": *"[0-9a-f]+"' | head -1; }
unit_is_up() { systemctl is-active --quiet "$1" && [ "$(systemctl show -p NRestarts --value "$1")" = 0 ]; }

check "a manifest that names another gateway stops the installer" eval '
    cp "$releases/release-manifest.json" /web/right
    manifest "$(printf %064d 0)" > "$releases/release-manifest.json"
    refused install_it && [ ! -e /usr/local/bin/hypermesh ]'
mv /web/right "$releases/release-manifest.json"
check "without --version it finds the beta and installs it" install_it
check "both programs start" eval 'hypermesh --version && gateway --version'

check "the node's unit starts" systemctl enable --now blockmatrix
check "and the node answers" within 20 node_id
first=$(node_id)

certificate /etc/hypermesh/certs/server "DNS:localhost"
mv /etc/hypermesh/certs/server.pem /etc/hypermesh/certs/server.crt
chown hypermesh /etc/hypermesh/certs/*
sed -i 's|^stoq_public_endpoint = .*|stoq_public_endpoint = "[::1]:9292"|' /etc/hypermesh/gateway.toml
check "the gateway's unit starts" systemctl enable --now gateway

# A person on the same machine, whose node knows nothing but the gateway
useradd -m person
cp /etc/hypermesh/certs/server.crt /home/person/gateway.pem
person() {
    runuser -u person -- env -C /home/person HOME=/home/person HYPERMESH_SOCK=/home/person/ctl.sock \
        hypermesh --data-dir /home/person/data --stoq-port 9393 "$@"
}
person --gateway localhost:8443 --gateway-cert gateway.pem --network-id trustnet-test connect public \
    >/home/person/log 2>&1 &
check "another node starts, knowing only the gateway" within 20 person --json status
check "and is linked to the node the gateway names" within 20 eval 'person --json peer list | grep -q "${first:12:16}"'

check "both units are up and were never restarted" eval 'unit_is_up blockmatrix && unit_is_up gateway'
echo "# mine" >> /etc/hypermesh/gateway.toml
check "installing again over a running node" install_it
check "keeps the gateway's settings" grep -q "# mine" /etc/hypermesh/gateway.toml
check "and after a restart it is the same node" eval '
    systemctl restart blockmatrix && within 20 node_id && [ "$(node_id)" = "$first" ]'
[ $failed = 0 ] || { journalctl -u blockmatrix -u gateway --no-pager | tail -40; tail -20 /home/person/log; }
exit $failed
