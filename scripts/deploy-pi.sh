#!/usr/bin/env bash
# Spielt Server und Weboberfläche auf den Pi. Aufruf vom Repo-Wurzelordner:
#   scripts/deploy-pi.sh <pfad/zur/aarch64/drivereloaded-server>
# Die Binärdatei kommt aus dem CI-Artefakt "drivereloaded-server-aarch64".
set -euo pipefail
BIN=${1:?Pfad zur aarch64-Binärdatei fehlt}
PI=${PI:-swbr@100.73.91.22}

(cd web && VITE_API=http npm run build)
tar -C web/dist -czf /tmp/dr-web.tgz .
scp "$BIN" /tmp/dr-web.tgz deploy/drivereloaded.service "$PI":/tmp/

ssh "$PI" 'set -e
  id drivereloaded >/dev/null 2>&1 || sudo useradd --system --no-create-home --shell /usr/sbin/nologin --groups media drivereloaded
  # Nie in einen fremden, schon gefüllten Ordner schreiben
  if [ -d /mnt/media/drive ] && [ "$(stat -c %U /mnt/media/drive)" != drivereloaded ] && [ -n "$(ls -A /mnt/media/drive)" ]; then
    echo "/mnt/media/drive existiert schon mit fremdem Inhalt, Abbruch" >&2; exit 1
  fi
  # setgid: neue Dateien gehören der Gruppe media, egal ob über DriveReloaded oder Samba angelegt
  sudo install -d -o drivereloaded -g media -m 2770 /mnt/media/drive
  sudo install -d /opt/drivereloaded/web
  sudo install -m 755 /tmp/drivereloaded-server /opt/drivereloaded/drivereloaded-server
  sudo rm -rf /opt/drivereloaded/web/* && sudo tar -C /opt/drivereloaded/web -xzf /tmp/dr-web.tgz
  sudo install -m 644 /tmp/drivereloaded.service /etc/systemd/system/drivereloaded.service
  sudo systemctl daemon-reload
  sudo systemctl enable drivereloaded
  sudo systemctl restart drivereloaded
  sleep 2
  systemctl is-active drivereloaded
  curl -fsS http://100.73.91.22:8080/api/health'
