#!/usr/bin/env bash
# Die Prüfungen laufen im Container, $… soll erst dort aufgelöst werden
# shellcheck disable=SC2016
# Prüft install.sh in einem Wegwerf-Container mit systemd (Ubuntu 24.04). Braucht Docker mit --privileged.
#   installer/test.sh <paket.tar.gz>
# Paket bauen: drivereloaded-server, drivereloaded-mcp, check.sh, web/ (gebaute Oberfläche), deploy/*.service in ein tar.gz.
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

pruefe "Erstinstallation auf der Systemplatte zeigt den Admin-Link und den Schlüssel der Sicherung" \
  'mkdir -p /mnt/sich && mount -t tmpfs tmpfs /mnt/sich && cd /root && DR_ORDNER=/ DR_BACKUP=/mnt/sich bash install.sh --paket paket.tar.gz | tee /tmp/aus &&
   grep -q "/einladung/" /tmp/aus && grep -q "Schlüssel der Sicherung" /tmp/aus'
pruefe "Datenordner gehört nur dem Dienst, Einstellungen nur root" \
  '[ "$(stat -c %U:%a /srv/drivereloaded)" = drivereloaded:700 ] && [ "$(stat -c %U:%a /etc/drivereloaded/install.conf)" = root:600 ]'
pruefe "Unit zeigt auf den gewählten Ordner" \
  'grep -qx "Environment=DR_DATA_DIR=/srv/drivereloaded" /etc/systemd/system/drivereloaded.service && grep -qx "RequiresMountsFor=/" /etc/systemd/system/drivereloaded.service'
pruefe "Zertifikat per http, Oberfläche und API per https" \
  'H=$(. /etc/drivereloaded/install.conf; echo $host)
   curl -fsS --resolve $H:80:127.0.0.1 http://$H/zertifikat -o /tmp/ca.crt && grep -q "BEGIN CERTIFICATE" /tmp/ca.crt &&
   curl -fsS --cacert /tmp/ca.crt --resolve $H:443:127.0.0.1 https://$H/ | grep -qi "<html" &&
   curl -fsS --cacert /tmp/ca.crt --resolve $H:443:127.0.0.1 https://$H/api/health | grep -q "\"ok\""'
pruefe "KI-Zugang läuft und verlangt unter /mcp ein Token" \
  'systemctl is-active -q drivereloaded-mcp && H=$(. /etc/drivereloaded/install.conf; echo $host) &&
   [ "$(curl -s -o /dev/null -w "%{http_code}" --cacert /tmp/ca.crt --resolve $H:443:127.0.0.1 https://$H/mcp)" = 401 ]'
pruefe "Fremdes Programm auf dem MCP-Port bricht die Einrichtung ab" \
  'systemctl stop drivereloaded-mcp && { perl -MIO::Socket::INET -e "\$s=IO::Socket::INET->new(LocalAddr=>q(127.0.0.1:8091),Listen=>1,ReuseAddr=>1) or die; sleep 20" & p=$!; } && sleep 1 &&
   source /root/install.sh && ! (mcp_einrichten 1) 2>/dev/null; r=$?; kill $p; wait $p || true; systemctl start drivereloaded-mcp; exit $r'
pruefe "Sicherung läuft und legt einen Stand an" \
  '[ "$(stat -c %a /etc/drivereloaded/restic.env)" = 600 ] && systemctl is-active -q drivereloaded-backup.timer &&
   systemctl start drivereloaded-backup && (set -a; . /etc/drivereloaded/restic.env; restic snapshots --json | grep -q "\"id\"") &&
   grep -qE "\"result\":\"ok\",\"last_run_at\":[0-9]+,\"last_ok_at\":[0-9]+" /var/lib/drivereloaded/backup.json && [ "$(stat -c %a /var/lib/drivereloaded/backup.json)" = 644 ]'
pruefe "rest-server: aus heisst skipped, Zertifikatsfehler heisst failed, last_ok_at bleibt" \
  'E=/etc/drivereloaded/restic.env; cp $E /tmp/env && B=/var/lib/drivereloaded/backup.json &&
   printf "RESTIC_REPOSITORY=rest:http://127.0.0.1:9/x\nRESTIC_PASSWORD=x\nRESTIC_HOST=127.0.0.1:9\n" >$E && /usr/local/sbin/drivereloaded-backup >/dev/null &&
   grep -qE "\"result\":\"skipped\".*\"last_ok_at\":[0-9]+" $B &&
   printf "RESTIC_REPOSITORY=rest:https://127.0.0.1:443/x\nRESTIC_PASSWORD=x\nRESTIC_HOST=127.0.0.1:443\n" >$E && ! /usr/local/sbin/drivereloaded-backup 2>/dev/null &&
   grep -q "\"result\":\"failed\".*Zertifikat" $B; r=$?; cp /tmp/env $E; exit $r'
pruefe "Sicherung auf derselben Platte wie die Daten wird abgelehnt" \
  'source /root/install.sh && ! (DR_ORDNER=/ DR_BACKUP=/var backup_waehlen /srv/drivereloaded) 2>/dev/null'
pruefe "Fehlt die Sicherungsplatte, legt die Sicherung nichts auf der Systemplatte an" \
  'umount /mnt/sich && ! systemctl start drivereloaded-backup 2>/dev/null && [ -z "$(ls -A /mnt/sich)" ] &&
   grep -qE "\"result\":\"failed\".*\"last_ok_at\":[0-9]+.*eingebunden" /var/lib/drivereloaded/backup.json'
pruefe "Beschädigtes Paket aus dem Download wird abgelehnt" \
  'mkdir -p /root/dl && cp /root/paket.tar.gz /root/dl/drivereloaded-$(uname -m).tar.gz && echo "0000  drivereloaded-$(uname -m).tar.gz" >/root/dl/drivereloaded-$(uname -m).tar.gz.sha256 &&
   cd /root && ! DR_QUELLE=file:///root/dl bash install.sh >/tmp/aus4 2>&1 && grep -q "Prüfsumme falsch" /tmp/aus4'
pruefe "Zweiter Lauf lädt das Paket, behält Einstellungen und sichert die Konten" \
  'cd /root/dl && sha256sum drivereloaded-$(uname -m).tar.gz >drivereloaded-$(uname -m).tar.gz.sha256 &&
   cd /root && DR_QUELLE=file:///root/dl bash install.sh >/tmp/aus2 2>&1 && grep -q "Bestehende Einrichtung" /tmp/aus2 && [ -z "$(ls -d /tmp/tmp.* 2>/dev/null | xargs -r -I{} find {} -name "drivereloaded-*.tar.gz")" ] && ! grep -q "/einladung/" /tmp/aus2 && ls /srv/drivereloaded/meta | grep -q "accounts.db.bak-" && [ -z "$(ls -A /mnt/sich)" ]'
pruefe "Ungültige Caddy-Konfiguration: Abbruch, alte Datei bleibt" \
  'cp /etc/caddy/Caddyfile /tmp/gut && printf "kaputt {\n" >/etc/caddy/Caddyfile && cp /etc/caddy/Caddyfile /tmp/vorher && cd /root &&
   ! bash install.sh --paket paket.tar.gz >/dev/null 2>&1 && cmp -s /etc/caddy/Caddyfile /tmp/vorher; r=$?; cp /tmp/gut /etc/caddy/Caddyfile; exit $r'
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
pruefe "Check: Heimnetz-Adresse ohne Fehler" 'bash /opt/drivereloaded/check.sh >/tmp/c1 && grep -q "Dienst läuft" /tmp/c1 && grep -q "nur im Heimnetz" /tmp/c1'
pruefe "Check: fremde Domain zeigt jeden offenen Punkt mit Hinweis" \
  '! bash /opt/drivereloaded/check.sh https://drive.example.invalid >/tmp/c2 && grep -q "nicht auflösbar" /tmp/c2 && grep -q "cloudflared ist nicht installiert" /tmp/c2 &&
   grep -q "nicht erreichbar" /tmp/c2 && grep -q "nicht auf https://drive.example.invalid" /tmp/c2 && grep -q "4 Punkt" /tmp/c2'
pruefe "Check: Wartungsmodus wird als solcher gemeldet" \
  'source /opt/drivereloaded/check.sh && curl() { echo "{\"status\":\"maintenance\"}"; } && pruefe_https https://x.example | grep -q Wartungsmodus'
pruefe "Check: lehnt unsinnige Adresse ab" 'bash /opt/drivereloaded/check.sh "https://x;rm -rf /" 2>/dev/null; [ $? = 2 ]'
pruefe "Update mit defektem Server fällt auf die alte Version zurück" \
  'mkdir -p /tmp/kaputt && tar -C /tmp/kaputt -xzf /root/paket.tar.gz && printf "#!/bin/sh\nexit 1\n" >/tmp/kaputt/drivereloaded-server &&
   tar -C /tmp/kaputt -czf /root/kaputt.tar.gz . && cd /root && ! bash install.sh --paket kaputt.tar.gz >/tmp/aus3 2>&1 &&
   grep -q "alte Version läuft wieder" /tmp/aus3 && ! cmp -s /opt/drivereloaded/drivereloaded-server /tmp/kaputt/drivereloaded-server &&
   systemctl is-active -q drivereloaded && [ ! -d /opt/drivereloaded.vorher ]'
pruefe "Entfernen lässt die Daten liegen" \
  'DR_JA=1 bash /opt/drivereloaded/install.sh --entfernen && [ ! -e /opt/drivereloaded ] && ! systemctl cat drivereloaded >/dev/null 2>&1 &&
   ! grep -q drivereloaded /etc/caddy/Caddyfile && [ -f /srv/drivereloaded/meta/accounts.db ]'
pruefe "Daten löschen nur den gemerkten Ordner, ohne Links, nur mit Bestätigung" \
  'cd /root && ln -s /srv /tmp/link &&
   ! DR_BESTAETIGUNG=/tmp/link/drivereloaded bash install.sh --daten-loeschen /tmp/link/drivereloaded 2>/dev/null &&
   ! DR_BESTAETIGUNG=/srv/drivereloaded/ bash install.sh --daten-loeschen /srv/drivereloaded/ 2>/dev/null &&
   ! DR_BESTAETIGUNG=falsch bash install.sh --daten-loeschen /srv/drivereloaded 2>/dev/null &&
   mkdir -p /tmp/x/drivereloaded && chown drivereloaded /tmp/x/drivereloaded &&
   ! DR_BESTAETIGUNG=/tmp/x/drivereloaded bash install.sh --daten-loeschen /tmp/x/drivereloaded 2>/dev/null && [ -d /tmp/x/drivereloaded ] &&
   [ -f /srv/drivereloaded/meta/accounts.db ] &&
   DR_BESTAETIGUNG=/srv/drivereloaded bash install.sh --daten-loeschen /srv/drivereloaded && [ ! -e /srv/drivereloaded ]'
pruefe "Ohne entfernte Einrichtung wird nichts gelöscht" \
  'mkdir -p /tmp/y/drivereloaded/meta && touch /tmp/y/drivereloaded/meta/accounts.db && ! DR_BESTAETIGUNG=/tmp/y/drivereloaded bash /root/install.sh --daten-loeschen /tmp/y/drivereloaded 2>/dev/null && [ -d /tmp/y/drivereloaded ]'
echo "Alle Prüfungen bestanden"
