#!/usr/bin/env bash
# Die Prüfungen laufen im Container, $… soll erst dort aufgelöst werden
# shellcheck disable=SC2016
# Prüft install.sh in einem Wegwerf-Container mit systemd (Ubuntu 24.04). Braucht Docker mit --privileged.
#   installer/test.sh <paket.tar.gz>
# Paket bauen: drivereloaded-server, drivereloaded-mcp, web/ (gebaute Oberfläche), deploy/*.service in ein tar.gz.
# DOCKER_ARGS reicht z. B. Proxy-Einstellungen für apt durch.
set -euo pipefail
PAKET=${1:?Paket fehlt}
HIER=$(cd "$(dirname "$0")" && pwd)
C=dr-installer-test

# shellcheck disable=SC2086
docker run -d --name $C --privileged --cgroupns=host -v /sys/fs/cgroup:/sys/fs/cgroup:rw ${DOCKER_ARGS:-} ubuntu:24.04 \
  bash -c 'apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq systemd systemd-sysv dbus fdisk >/dev/null && exec /sbin/init' >/dev/null
trap 'docker rm -f $C >/dev/null' EXIT
for _ in $(seq 120); do docker exec $C systemctl is-system-running 2>/dev/null | grep -qE 'running|degraded' && break; sleep 2; done
docker cp "$PAKET" $C:/root/paket.tar.gz
docker cp "$HIER/install.sh" $C:/root/install.sh

pruefe() { echo "• $1"; docker exec $C bash -c "$2" || { echo "FEHLGESCHLAGEN: $1" >&2; exit 1; }; }

pruefe "Erstinstallation auf der Systemplatte zeigt den Admin-Link" \
  'cd /root && DR_ORDNER=/ bash install.sh --paket paket.tar.gz | tee /tmp/aus && grep -q "/einladung/" /tmp/aus'
pruefe "Datenordner gehört nur dem Dienst" \
  '[ "$(stat -c %U:%a /srv/drivereloaded)" = drivereloaded:700 ]'
pruefe "Unit zeigt auf den gewählten Ordner" \
  'grep -qx "Environment=DR_DATA_DIR=/srv/drivereloaded" /etc/systemd/system/drivereloaded.service && grep -qx "RequiresMountsFor=/" /etc/systemd/system/drivereloaded.service'
pruefe "Zertifikat per http, Oberfläche und API per https" \
  'H=$(. /etc/drivereloaded/install.conf; echo $host)
   curl -fsS --resolve $H:80:127.0.0.1 http://$H/zertifikat -o /tmp/ca.crt && grep -q "BEGIN CERTIFICATE" /tmp/ca.crt &&
   curl -fsS --cacert /tmp/ca.crt --resolve $H:443:127.0.0.1 https://$H/ | grep -qi "<html" &&
   curl -fsS --cacert /tmp/ca.crt --resolve $H:443:127.0.0.1 https://$H/api/health | grep -q "\"ok\""'
pruefe "Zweiter Lauf behält Einstellungen und sichert die Konten" \
  'cd /root && bash install.sh --paket paket.tar.gz >/tmp/aus2 2>&1 && grep -q "Bestehende Einrichtung" /tmp/aus2 && ! grep -q "/einladung/" /tmp/aus2 && ls /srv/drivereloaded/meta | grep -q "accounts.db.bak-"'
pruefe "Ungültige Caddy-Konfiguration: Abbruch, alte Datei bleibt" \
  'printf "kaputt {\n" >/etc/caddy/Caddyfile && cp /etc/caddy/Caddyfile /tmp/vorher && cd /root &&
   ! bash install.sh --paket paket.tar.gz >/dev/null 2>&1 && cmp -s /etc/caddy/Caddyfile /tmp/vorher'
pruefe "Fremder, gefüllter Ordner bricht ab und bleibt unverändert" \
  'mkdir -p /tmp/f && touch /tmp/f/x && source /root/install.sh && ! (datenordner_anlegen /tmp/f) 2>/dev/null && [ "$(stat -c %U /tmp/f)" = root ] && [ -f /tmp/f/x ]'
# ist_leer direkt an Loop-Geräten (leere_platten selbst listet nur echte Platten)
leer() { docker exec $C bash -c "source /root/install.sh; set +e; truncate -s 64M /tmp/t.img; $1; L=\$(losetup -f --show /tmp/t.img); ist_leer \$L; r=\$?; losetup -d \$L; rm /tmp/t.img; exit \$r"; }
echo "• Genullte Platte gilt als leer"; leer "true" || { echo "FEHLGESCHLAGEN" >&2; exit 1; }
for fall in "mkfs.ext4 -q /tmp/t.img" "mkfs.ext4 -q -E offset=1048576 /tmp/t.img 60M" \
  "printf x | dd of=/tmp/t.img bs=1 seek=8388608 conv=notrunc status=none" \
  "printf x | dd of=/tmp/t.img bs=1 seek=67000000 conv=notrunc status=none"; do
  echo "• Nicht leer: $fall"; ! leer "$fall" || { echo "FEHLGESCHLAGEN: gilt als leer" >&2; exit 1; }
done
pruefe "Falsche Bestätigung formatiert nicht" \
  'truncate -s 64M /tmp/e.img && L=$(losetup -f --show /tmp/e.img) && source /root/install.sh &&
   leere_platten() { printf "%s\t64M\n" "$L"; } && eingabe() { echo nein; } &&
   ! (formatieren $L) 2>/dev/null && [ -z "$(wipefs -n $L)" ]; r=$?; losetup -d $L; exit $r'
echo "Alle Prüfungen bestanden"
