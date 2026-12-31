#!/usr/bin/env bash
# Runs as root on the public machine; deploy-to-gcp.sh brings it there. Safe to run again.
#
#   setup.sh <name of the machine>
#
# Installs the archive that lies beside it, as it came with whoever logged in, or else the newest
# signed release. Its own folder is gone afterwards.
set -euo pipefail

name=$1
here=$(cd "$(dirname "$0")" && pwd)
trap 'rm -rf "$here"' EXIT
export DEBIAN_FRONTEND=noninteractive

echo "== System"
apt-get update -qq
apt-get upgrade -y -qq >/dev/null
apt-get install -y -qq certbot curl openssl unattended-upgrades >/dev/null
cat > /etc/apt/apt.conf.d/60public-node <<'CONF'
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
Unattended-Upgrade::Automatic-Reboot "true";
Unattended-Upgrade::Automatic-Reboot-Time "09:30";
CONF
mkdir -p /etc/systemd/journald.conf.d
printf '[Journal]\nSystemMaxUse=500M\n' > /etc/systemd/journald.conf.d/public-node.conf
systemctl restart systemd-journald

echo "== HyperMesh"
archive=$(find "$here" -name 'hypermesh-*.tar.gz')
bash "$here/install.sh" ${archive:+--no-verify --archive "$archive"}
sed -i -e 's|^# web_addr = |web_addr = |' \
    -e "s|^stoq_public_endpoint = .*|stoq_public_endpoint = \"$name:9292\"|" /etc/hypermesh/gateway.toml
for unit in blockmatrix:node gateway:gateway; do
    install -D -m 644 "$here/${unit#*:}.conf" "/etc/systemd/system/${unit%:*}.service.d/public.conf"
done
systemctl daemon-reload
systemctl enable --quiet blockmatrix gateway
systemctl restart blockmatrix

echo "== Certificate"
# Asked for over port 80, so that nothing on this machine can change the domain's DNS.
hook=/etc/letsencrypt/renewal-hooks/deploy/hypermesh.sh
mkdir -p "$(dirname "$hook")"
cat > "$hook" <<'HOOK'
#!/bin/sh
set -e
install -m 640 -g hypermesh-gateway "$RENEWED_LINEAGE/fullchain.pem" /etc/hypermesh/certs/server.crt
install -m 640 -g hypermesh-gateway "$RENEWED_LINEAGE/privkey.pem" /etc/hypermesh/certs/server.key
systemctl restart gateway
HOOK
chmod 755 "$hook"
certbot certonly --standalone --non-interactive --agree-tos --register-unsafely-without-email \
    --key-type ecdsa --keep-until-expiring -d "$name"
RENEWED_LINEAGE=/etc/letsencrypt/live/$name "$hook"

sleep 3
systemctl is-active blockmatrix gateway
