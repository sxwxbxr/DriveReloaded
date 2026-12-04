#!/usr/bin/env bash
# Spielt Server, MCP-Dienst und Weboberfläche auf den Pi. Aufruf vom Repo-Wurzelordner:
#   scripts/deploy-pi.sh <ordner mit drivereloaded-server und drivereloaded-mcp>
# Beide Binärdateien kommen aus dem CI-Artefakt "drivereloaded-aarch64".
set -euo pipefail
BIN=${1:?Ordner mit den aarch64-Binärdateien fehlt}
PI=${PI:-swbr@100.73.91.22}

(cd web && VITE_API=http npm run build)
tar -C web/dist -czf /tmp/dr-web.tgz .
scp "$BIN/drivereloaded-server" "$BIN/drivereloaded-mcp" /tmp/dr-web.tgz deploy/drivereloaded.service deploy/drivereloaded-mcp.service \
  deploy/drivereloaded-smart.service deploy/drivereloaded-smart.timer \
  deploy/drivereloaded-smart-test.service deploy/drivereloaded-smart-test.path "$PI":/tmp/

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
  # Konten sichern, bevor ein neues Binary sie migriert; nur die letzten 2 Sicherungen bleiben (Seya, 3.12.)
  DB=/mnt/media/drive/meta/accounts.db
  if sudo test -f $DB; then
    BAK=$DB.bak-$(date +%Y%m%d-%H%M%S)
    sudo -u drivereloaded sqlite3 $DB ".backup $BAK"
    [ "$(sudo -u drivereloaded sqlite3 $BAK "pragma integrity_check")" = ok ] || { echo "Sicherung $BAK defekt, Abbruch" >&2; exit 1; }
    sudo ls -1 /mnt/media/drive/meta | grep "^accounts\.db\.bak-" | sort | head -n -2 | while read -r old; do sudo rm -f "/mnt/media/drive/meta/$old"; done
  fi
  sudo install -d /opt/drivereloaded/web
  sudo install -m 755 /tmp/drivereloaded-server /tmp/drivereloaded-mcp /opt/drivereloaded/
  sudo rm -rf /opt/drivereloaded/web/* && sudo tar -C /opt/drivereloaded/web -xzf /tmp/dr-web.tgz
  sudo install -m 644 /tmp/drivereloaded.service /tmp/drivereloaded-mcp.service /tmp/drivereloaded-smart.service \
    /tmp/drivereloaded-smart.timer /tmp/drivereloaded-smart-test.service /tmp/drivereloaded-smart-test.path /etc/systemd/system/
  HOST=$(tailscale status --json | python3 -c "import json,sys; print(json.load(sys.stdin)[\"Self\"][\"DNSName\"].rstrip(\".\"))")
  # Einmal gesetzte Adresse (z. B. https://drive.sweber.dev) bleibt: Passkeys hängen an ihr. Nur beim ersten Deploy die Tailscale-Adresse.
  if ! grep -q "^DR_ORIGIN=" /etc/drivereloaded.env 2>/dev/null; then
    echo "DR_ORIGIN=https://$HOST" | sudo tee /etc/drivereloaded.env >/dev/null
  fi
  echo "Adresse: $(grep "^DR_ORIGIN=" /etc/drivereloaded.env)"
  sudo systemctl daemon-reload
  sudo systemctl enable drivereloaded drivereloaded-mcp
  # SMART als root, getrennt vom Dienst: Werte stündlich, Kurztest auf Anforderung der Admin-Seite
  sudo systemctl enable --now drivereloaded-smart.timer drivereloaded-smart-test.path
  sudo systemctl start drivereloaded-smart.service
  sudo systemctl restart drivereloaded drivereloaded-mcp
  # HTTPS mit dem Tailscale-Zertifikat, nur im Tailnet (nicht funnel); /mcp geht an den MCP-Dienst.
  # Voraussetzung: MagicDNS und HTTPS-Zertifikate sind im Tailnet aktiviert (Admin-Konsole, DNS).
  sudo tailscale serve --bg --https=443 http://127.0.0.1:8080 >/dev/null
  sudo tailscale serve --bg --https=443 --set-path /mcp http://127.0.0.1:8091 >/dev/null
  # Start dauert auf der Platte bis ~15 s (SQLite-fsyncs), deshalb warten statt einmal fragen
  for i in $(seq 30); do curl -fsS "https://$HOST/api/health" 2>/dev/null && break; sleep 1; done
  echo
  systemctl is-active drivereloaded drivereloaded-mcp
  curl -fsS "https://$HOST/api/health"'
