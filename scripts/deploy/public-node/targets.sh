#!/usr/bin/env bash
# Put up the targets of docs/guides/BREAK_IT.md on the public node, once, and publish their list as
# the package break-it. Runs as root there:
#
#   ssh <machine> sudo bash -s < scripts/deploy/public-node/targets.sh
#
# What the private asset and the flag say is known to nobody: only their hashes are written down.
set -euo pipefail
export HYPERMESH_SOCK=/run/hypermesh/ctl.sock

work=/var/lib/hypermesh/blockmatrix/targets
[ ! -e "$work" ] || { echo "the targets are up: $work/break-it/TARGETS.md"; exit 0; }
install -d -m 750 -o hypermesh -g hypermesh "$work" "$work/break-it"

field() { python3 -c 'import json, sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1"; }
hash_of() { sha256sum < "$1" | cut -d' ' -f1; }
say() { # <file> <text>, with something in it that nobody can guess
    printf '%s %s\n' "$2" "$(head -c 24 /dev/urandom | base64)" > "$1"
    chown hypermesh:hypermesh "$1"
}

say "$work/private.txt" "You have read what was never shared."
private=$(hypermesh store "$work/private.txt" --privacy private --scope network | field asset_id)
private_hash=$(hash_of "$work/private.txt")
rm "$work/private.txt"

say "$work/public.txt" "Change one byte of this without anybody noticing."
public=$(hypermesh store "$work/public.txt" --privacy public --scope network | field asset_id)
address=$(ip -6 -o addr show scope global | awk '{ sub("/.*", "", $4); print $4; exit }')
hypermesh dns register break-me --addr "$address" --asset "$public" > /dev/null

say /var/lib/hypermesh/flag "You are in. Stop here, and tell us."
chown root:hypermesh /var/lib/hypermesh/flag
chmod 440 /var/lib/hypermesh/flag

node=$(hypermesh status | field node_id)
cat > "$work/break-it/package.toml" <<TOML
[package]
name = "break-it"
version = "1.0.0"
license = "BUSL-1.1"
description = "What to attack on the public node of HyperMesh"
TOML
cat > "$work/break-it/TARGETS.md" <<LIST
# Targets on trust.hypermesh.online

Put up on $(date -u +%F). The rules and the other targets: docs/guides/BREAK_IT.md in
https://github.com/hypermesh-online/hypermesh, or https://hypermesh.online/developers/docs/start/break-it/

The node: $node

1. Read what is private.
   Asset $private
   The SHA-256 of its content is $private_hash
2. Write in our name.
   Add a change to either asset here that our node did not sign, and have an unchanged node take it.
   Or have one believe that the name break-me stands for another asset than the next one.
3. Swap the content.
   Asset $public
   The SHA-256 of its content is $(hash_of "$work/public.txt")
6. Get in.
   /var/lib/hypermesh/flag
   Its SHA-256 is $(hash_of /var/lib/hypermesh/flag)

4, 5 and 8 need only nodes of your own. 7 is the node and the gateway themselves.
LIST
chown -R hypermesh:hypermesh "$work/break-it"
hypermesh package publish "$work/break-it"
echo "hypermesh package install break-it@$node"
