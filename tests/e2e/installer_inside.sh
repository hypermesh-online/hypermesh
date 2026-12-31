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
export CURL_CA_BUNDLE=/web/github.pem

# What GitHub would answer
releases=/web/hypermesh-online/hypermesh/releases/download/$version
api=/web/repos/hypermesh-online/hypermesh
mkdir -p "$releases" "$api"
cp "/packed/$archive" "$releases/"
mkdir /web/program && tar xzf "/packed/$archive" -C /web/program --strip-components 1
signer() { # <name> <command...>, as scripts/release/sign.sh has it
    HYPERMESH_SOCK=/web/$1/ctl.sock /web/program/hypermesh --json --data-dir "/web/$1" "${@:2}"
}
sign() { # <name>
    (cd "$releases" && sha256sum -- *.tar.gz > SHA256SUMS && signer "$1" trustchain sign SHA256SUMS) >/dev/null
}
for name in ours another; do mkdir -m 700 "/web/$name" && signer "$name" status >/dev/null; done
printf '[{"url": "x", "tag_name": "%s", "prerelease": true}]' "$version" > "$api/releases?per_page=1"
certificate() { # <file without ending> <names>
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 2 -subj "/CN=test" \
        -addext "subjectAltName=$2" -addext "basicConstraints=critical,CA:FALSE" -keyout "$1.key" -out "$1.pem" 2>/dev/null
}
certificate /web/github "DNS:github.com,DNS:api.github.com"
(cd /web && exec openssl s_server -quiet -accept 443 -cert github.pem -key github.key -WWW) >/dev/null 2>&1 &
within 10 curl -s -o /dev/null "https://api.github.com/repos/hypermesh-online/hypermesh/releases?per_page=1"
within 30 systemctl is-system-running --quiet

# The script as it is, but for whose signature it trusts
echo first > /web/first
our_node=$(signer ours trustchain sign /web/first | grep -oE '[0-9a-f]{64}')
ours=$(/web/program/hypermesh --json trustchain verify /web/first --by "$our_node" | sed -n 's/.*"root_key": "\(.*\)\\n".*/\1/p')
sed -z "s|\nSIGNER=\"[^\"]*\"|\nSIGNER=\"$ours\"|" /install.sh > /web/install.sh
install_it() { bash < /web/install.sh; }
nothing_there() { [ ! -e /usr/local/bin/hypermesh ] && [ ! -e /etc/hypermesh ]; }
node_id() { hypermesh --json status | grep -oE '"node_id": *"[0-9a-f]+"' | head -1; }
unit_is_up() { systemctl is-active --quiet "$1" && [ "$(systemctl show -p NRestarts --value "$1")" = 0 ]; }

check "a release that nobody signed is not installed" eval 'refused install_it && nothing_there'
sign another
check "nor one that somebody else signed" eval 'refused install_it && nothing_there'
sign ours
cp "$releases/$archive" /web/right
echo more >> "$releases/$archive"
check "nor an archive that is not the signed one" eval 'refused install_it && nothing_there'
mv /web/right "$releases/$archive"
check "without --version it finds the beta and installs it" install_it
check "the installed node checks who signed it" hypermesh trustchain verify "$releases/SHA256SUMS" --by "$our_node"
check "both programs start" eval 'hypermesh --version && gateway --version'

check "the node's unit starts" systemctl enable --now blockmatrix
check "and the node answers" within 20 node_id
first=$(node_id)

certificate /etc/hypermesh/certs/server "DNS:localhost"
mv /etc/hypermesh/certs/server.pem /etc/hypermesh/certs/server.crt
chown root:hypermesh-gateway /etc/hypermesh/certs/* && chmod 640 /etc/hypermesh/certs/*
sed -i 's|^stoq_public_endpoint = .*|stoq_public_endpoint = "[::1]:9292"|' /etc/hypermesh/gateway.toml
# 443 is taken by what stands in for GitHub; 444 needs the same permission.
sed -i 's|^# web_addr = .*|web_addr = "[::]:444"|' /etc/hypermesh/gateway.toml
check "the gateway's unit starts" systemctl enable --now gateway

# A person on the same machine, whose node knows nothing but the gateway
useradd -m person
install -m 644 /etc/hypermesh/certs/server.crt /home/person/gateway.pem
person() {
    runuser -u person -- env -C /home/person HOME=/home/person HYPERMESH_SOCK=/home/person/ctl.sock \
        hypermesh --data-dir /home/person/data --stoq-port 9393 "$@"
}
person --gateway localhost:8443 --gateway-cert gateway.pem --network-id mesh connect public \
    >/home/person/log 2>&1 &
check "another node starts, knowing only the gateway" within 20 person --json status
check "and is linked to the node the gateway names" within 20 eval 'person --json peer list | grep -q "${first:12:16}"'

alone() { runuser -u person -- env -C /home/person HOME=/home/person hypermesh "$@"; }
check "somebody without a node is told that the service is not theirs" eval '
    ! said=$(alone store gateway.pem 2>&1) && grep -q "Put .sudo. before the command" <<<"$said" && [ ! -e /home/person/.blockmatrix ]'
settings=/var/lib/hypermesh/.hypermesh/config.toml
lent() { hypermesh --json status | grep -oE '"limit_bytes": *[0-9]+' | grep -oE '[0-9]+'; }
check "the service takes a setting made as the guide says" eval '
    hypermesh --config $settings config set lend.storage 1GB && systemctl restart blockmatrix && within 20 node_id &&
    [ "$(lent)" -le 1073741824 ]'
echo HYPERMESH_GATEWAY=nowhere.invalid:8443 > /etc/hypermesh/node.env
check "and joins through the gateway in node.env" eval '
    systemctl restart blockmatrix; within 20 eval "journalctl -u blockmatrix | grep -q nowhere.invalid:8443"'
rm /etc/hypermesh/node.env
systemctl reset-failed blockmatrix; systemctl restart blockmatrix

check "a browser gets the page" eval '
    curl -s --cacert /etc/hypermesh/certs/server.crt https://localhost:444/ | grep -q "How to connect"'
check "both units are up, and nothing had to restart them" within 20 eval 'unit_is_up blockmatrix && unit_is_up gateway && node_id'
echo "# mine" >> /etc/hypermesh/gateway.toml
check "installing again over a running node" install_it
check "keeps the gateway's settings" grep -q "# mine" /etc/hypermesh/gateway.toml
check "and after a restart it is the same node" eval '
    systemctl restart blockmatrix && within 20 node_id && [ "$(node_id)" = "$first" ]'
[ $failed = 0 ] || { journalctl -u blockmatrix -u gateway --no-pager | tail -40; tail -20 /home/person/log; }
exit $failed
