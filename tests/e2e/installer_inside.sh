#!/usr/bin/env bash
# Runs inside the machine that installer.sh starts.
set -uo pipefail
source /e2e/github_inside.sh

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
sed -i 's|^# web_addr = .*|web_addr = "[::]:443"|' /etc/hypermesh/gateway.toml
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
    curl -s --cacert /etc/hypermesh/certs/server.crt https://localhost/ | grep -q "How to connect"'
check "both units are up, and nothing had to restart them" within 20 eval 'unit_is_up blockmatrix && unit_is_up gateway && node_id'
echo "# mine" >> /etc/hypermesh/gateway.toml
check "installing again over a running node" install_it
check "keeps the gateway's settings" grep -q "# mine" /etc/hypermesh/gateway.toml
check "and after a restart it is the same node" eval '
    systemctl restart blockmatrix && within 20 node_id && [ "$(node_id)" = "$first" ]'

# What an update does. The newer releases hold the same programs, one byte longer, or one that does not run
update_by_itself() { systemctl start hypermesh-update; }
the_log() { journalctl -u hypermesh-update --no-pager -o cat "$@"; }
is_there() { [ "$(sha256sum < "/web/hypermesh-$1-$target/hypermesh")" = "$(sha256sum < /usr/local/bin/hypermesh)" ]; }
same_node_is_up() { within 20 node_id && [ "$(node_id)" = "$first" ] && systemctl is-active --quiet gateway; }
check "there is nothing to update to" eval 'hypermesh update | grep -q "nothing newer"'
next_release v0.0.1 ours
check "an older release is none, though we signed it" eval 'hypermesh update | grep -q "nothing newer" && is_there "$version"'
next_release v98.0.0 another
check "a newer one that somebody else signed is not installed" eval 'refused update_by_itself && is_there "$version" && same_node_is_up'
next_release v99.0.0 ours
check "somebody who is not root is told to be" eval '
    ! said=$(runuser -u person -- env CURL_HOME=/web hypermesh update 2>&1) && grep -q "Put .sudo. before" <<<"$said"'
check "the service installs a newer one that we signed" eval 'update_by_itself && is_there v99.0.0'
check "and the same node runs again, and the gateway" same_node_is_up
next_release v100.0.0 ours '#!/bin/false'
check "if the new node does not start, the old one is back" eval 'refused update_by_itself && is_there v99.0.0 && same_node_is_up'
check "and it does not try that release again by itself" eval 'update_by_itself && the_log -n 5 | grep -q "did not work here before"'
check "looking for updates can be left to the machine" eval 'bash /web/install.sh --version v99.0.0 --auto-update && systemctl is-active --quiet hypermesh-update.timer'
[ $failed = 0 ] || { the_log | tail -40; } # and of the rest:
[ $failed = 0 ] || { journalctl -u blockmatrix -u gateway --no-pager | tail -40; tail -20 /home/person/log; }
exit $failed
