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
  id drivereloaded >/dev/null 2>&1 || sudo useradd --system --user-group --no-create-home --shell /usr/sbin/nologin drivereloaded
  # Nie in einen fremden, schon gefüllten Ordner schreiben
  if [ -d /mnt/media/drive ] && [ "$(stat -c %U /mnt/media/drive)" != drivereloaded ] && [ -n "$(ls -A /mnt/media/drive)" ]; then
    echo "/mnt/media/drive existiert schon mit fremdem Inhalt, Abbruch" >&2; exit 1
  fi
  # Strikt getrennt von Samba ([media] arbeitet als swbr): nur der Dienst kommt hinein (Seya, 3.12.)
  sudo install -d -o drivereloaded -g drivereloaded -m 0700 /mnt/media/drive
  # Prüfung: was Samba darf, darf swbr; swbr darf nicht hinein
  if sudo -u swbr test -r /mnt/media/drive; then echo "/mnt/media/drive für swbr lesbar, Abbruch" >&2; exit 1; fi
  sudo install -d /opt/drivereloaded/web
  sudo install -m 755 /tmp/drivereloaded-server /opt/drivereloaded/drivereloaded-server
  sudo rm -rf /opt/drivereloaded/web/* && sudo tar -C /opt/drivereloaded/web -xzf /tmp/dr-web.tgz
  sudo install -m 644 /tmp/drivereloaded.service /etc/systemd/system/drivereloaded.service
  HOST=$(tailscale status --json | python3 -c "import json,sys; print(json.load(sys.stdin)[\"Self\"][\"DNSName\"].rstrip(\".\"))")
  echo "DR_ORIGIN=https://$HOST" | sudo tee /etc/drivereloaded.env >/dev/null
  sudo systemctl daemon-reload
  sudo systemctl enable drivereloaded
  sudo systemctl restart drivereloaded
  # HTTPS mit dem Tailscale-Zertifikat, nur im Tailnet (nicht funnel).
  # Voraussetzung: MagicDNS und HTTPS-Zertifikate sind im Tailnet aktiviert (Admin-Konsole, DNS).
  sudo tailscale serve --bg --https=443 http://127.0.0.1:8080 >/dev/null
  sleep 2
  systemctl is-active drivereloaded
  curl -fsS "https://$HOST/api/health"'
