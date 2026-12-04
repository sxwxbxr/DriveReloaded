#!/usr/bin/env bash
# Sichert den Datenordner per restic auf den Home-PC (rest-server, append-only) oder eine andere Platte. Läuft als root per Timer.
# Ist der PC aus, scheitert der Lauf still und der nächste holt nach. Zugang in /etc/drivereloaded/restic.env
# (RESTIC_HOST nur beim rest-server; DR_DATA_DIR setzt der Installer, auf dem Pi gilt der Standard).
set -euo pipefail
STAGE=/var/lib/drivereloaded/backup-db
set -a
# shellcheck source=/dev/null
. /etc/drivereloaded/restic.env
set +a
DATA=${DR_DATA_DIR:-/mnt/media/drive}

if [ -n "${RESTIC_HOST:-}" ]; then
  # PC nicht erreichbar: kein Fehler, nur ein Hinweis im Journal
  if ! curl -s -m 10 -o /dev/null "http://${RESTIC_HOST}/"; then
    echo "Home-PC nicht erreichbar, nächster Versuch beim nächsten Lauf"; exit 0
  fi
elif [ ! -f "$RESTIC_REPOSITORY/config" ]; then
  # Sonst legte restic init die Sicherung auf der Systemplatte an, wenn die Sicherungsplatte fehlt
  echo "Sicherung $RESTIC_REPOSITORY nicht gefunden, ist die Platte eingebunden?" >&2; exit 1
fi
restic cat config >/dev/null 2>&1 || restic init

# SQLite nie als laufende Datei kopieren: konsistente Kopien per .backup, Pfade wie unter $DATA
rm -rf "$STAGE"; mkdir -p "$STAGE"; chmod 0700 "$STAGE"
# Nur die Datenbanken des Dienstes (meta/ oben und je Ablage), nie Nutzerdateien wie Thumbs.db
find "$DATA" -maxdepth 4 -type f \( -path "$DATA/meta/*.db" -o -path "$DATA/*/*/meta/*.db" \) | while read -r db; do
  out="$STAGE/${db#"$DATA"/}"; mkdir -p "$(dirname "$out")"
  sqlite3 "$db" ".backup '$out'"
done

restic backup --host pi-drive --tag drivereloaded \
  --exclude "$DATA/meta/*.db" --exclude "$DATA/meta/*.db-wal" --exclude "$DATA/meta/*.db-shm" \
  --exclude "$DATA/meta/*.bak-*" --exclude "$DATA/*/*/meta/*.db" --exclude "$DATA/*/*/meta/*.db-wal" \
  --exclude "$DATA/*/*/meta/*.db-shm" --exclude "$DATA/*/*/meta/tmp" --exclude "$DATA/uploads" \
  "$DATA" "$STAGE"
rm -rf "$STAGE"
