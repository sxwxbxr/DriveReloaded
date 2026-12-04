#!/usr/bin/env bash
# Sichert /mnt/media/drive per restic auf den Home-PC (rest-server, append-only). Läuft als root per Timer.
# Ist der PC aus, scheitert der Lauf still und der nächste holt nach. Zugang in /etc/drivereloaded/restic.env.
set -euo pipefail
DATA=/mnt/media/drive
STAGE=/var/lib/drivereloaded/backup-db
# shellcheck disable=SC1091
set -a; . /etc/drivereloaded/restic.env; set +a

# PC nicht erreichbar: kein Fehler, nur ein Hinweis im Journal
if ! curl -s -m 10 -o /dev/null "http://${RESTIC_HOST}/"; then
  echo "Home-PC nicht erreichbar, nächster Versuch beim nächsten Lauf"; exit 0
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
