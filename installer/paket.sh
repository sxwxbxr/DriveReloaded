#!/usr/bin/env bash
# Baut das Installationspaket für install.sh aus fertigen Programmen und der gebauten Weboberfläche.
#   installer/paket.sh <ordner mit drivereloaded-server und -mcp> <web/dist> <ziel.tar.gz>
set -euo pipefail
BIN=${1:?Ordner mit den Programmen fehlt}
WEB=${2:?gebaute Weboberfläche fehlt}
ZIEL=${3:?Zieldatei fehlt}
HIER=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$(dirname "$ZIEL")"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
install -m 755 "$BIN/drivereloaded-server" "$BIN/drivereloaded-mcp" "$HIER/check.sh" "$tmp/"
cp -r "$WEB" "$tmp/web"
mkdir "$tmp/deploy" && cp "$HIER"/../deploy/*.service "$HIER"/../deploy/*.timer "$HIER"/../deploy/*.path "$HIER"/../deploy/drivereloaded-backup.sh "$tmp/deploy/"
[ -f "$tmp/web/index.html" ] || { echo "$WEB/index.html fehlt" >&2; exit 1; }
tar -C "$tmp" -czf "$ZIEL" .
(cd "$(dirname "$ZIEL")" && sha256sum "$(basename "$ZIEL")" >"$(basename "$ZIEL").sha256")
echo "$ZIEL"
