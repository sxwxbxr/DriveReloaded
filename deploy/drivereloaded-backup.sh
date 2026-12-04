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

# Ergebnis für /admin/status (DR_BACKUP_JSON): ok, skipped (Ziel aus) oder failed; Ziel ohne Zugangsdaten
STATUS=/var/lib/drivereloaded/backup.json
START=$(date +%s)
GEMELDET=""
json() { printf '"%s"' "$(printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g')"; }
# Zeiten in Unix-Sekunden; last_ok_at bleibt bei skipped/failed aus dem letzten Stand
melde() {
  local nachricht=null jetzt ok
  jetzt=$(date +%s)
  [ -z "${2:-}" ] || nachricht=$(json "$2")
  if [ "$1" = ok ]; then ok=$jetzt; else ok=$(sed -n 's/.*"last_ok_at":\([0-9]*\).*/\1/p' "$STATUS" 2>/dev/null || true); fi
  mkdir -p "$(dirname "$STATUS")"
  printf '{"result":"%s","last_run_at":%d,"last_ok_at":%s,"duration_secs":%d,"target":%s,"message":%s}\n' \
    "$1" "$jetzt" "${ok:-null}" $((jetzt - START)) "$(json "${RESTIC_HOST:-$RESTIC_REPOSITORY}")" "$nachricht" >"$STATUS.tmp"
  chmod 644 "$STATUS.tmp" && mv "$STATUS.tmp" "$STATUS"
  GEMELDET=1
}
beim_ende() {
  local rc=$?
  [ "$rc" = 0 ] || [ -n "$GEMELDET" ] || melde failed "Sicherung fehlgeschlagen (Exit $rc), Log: journalctl -u drivereloaded-backup"
}
trap beim_ende EXIT

if [ -n "${RESTIC_HOST:-}" ]; then
  # Schema wie im Repository (http oder https). Nur "nicht erreichbar" ist kein Fehler (PC aus), alles andere schon (z. B. Zertifikat)
  schema=${RESTIC_REPOSITORY#rest:} schema=${schema%%://*}
  rc=0; curl -s -m 10 -o /dev/null "$schema://${RESTIC_HOST}/" || rc=$?
  case $rc in
    0) ;;
    6 | 7 | 28) echo "Ziel nicht erreichbar, nächster Versuch beim nächsten Lauf"; melde skipped "Ziel nicht erreichbar"; exit 0 ;;
    *) echo "Ziel antwortet nicht sauber (curl $rc)" >&2; melde failed "Ziel antwortet nicht sauber (curl-Fehler $rc, z. B. Zertifikat)"; exit 1 ;;
  esac
elif [ ! -f "$RESTIC_REPOSITORY/config" ]; then
  # Sonst legte restic init die Sicherung auf der Systemplatte an, wenn die Sicherungsplatte fehlt
  echo "Sicherung $RESTIC_REPOSITORY nicht gefunden, ist die Platte eingebunden?" >&2
  melde failed "Sicherungsordner nicht gefunden, ist die Platte eingebunden?"; exit 1
fi
restic cat config >/dev/null 2>&1 || restic init

# SQLite nie als laufende Datei kopieren: konsistente Kopien per .backup, Pfade wie unter $DATA
rm -rf "$STAGE"; mkdir -p "$STAGE"; chmod 0700 "$STAGE"
# Nur die Datenbanken des Dienstes (meta/ und vaults/ oben, meta/ je Ablage), nie Nutzerdateien wie Thumbs.db
find "$DATA" -maxdepth 4 -type f \( -path "$DATA/meta/*.db" -o -path "$DATA/vaults/*.db" -o -path "$DATA/*/*/meta/*.db" \) | while read -r db; do
  out="$STAGE/${db#"$DATA"/}"; mkdir -p "$(dirname "$out")"
  sqlite3 "$db" ".backup '$out'"
done

restic backup --host "${DR_BACKUP_HOST:-pi-drive}" --tag drivereloaded \
  --exclude "$DATA/meta/*.db" --exclude "$DATA/meta/*.db-wal" --exclude "$DATA/meta/*.db-shm" \
  --exclude "$DATA/meta/*.bak-*" --exclude "$DATA/vaults/*.db" --exclude "$DATA/vaults/*.db-wal" --exclude "$DATA/vaults/*.db-shm" --exclude "$DATA/*/*/meta/*.db" --exclude "$DATA/*/*/meta/*.db-wal" \
  --exclude "$DATA/*/*/meta/*.db-shm" --exclude "$DATA/*/*/meta/tmp" --exclude "$DATA/uploads" \
  "$DATA" "$STAGE"
rm -rf "$STAGE"
melde ok
