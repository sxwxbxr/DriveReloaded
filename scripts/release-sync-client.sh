#!/usr/bin/env bash
# Baut den Sync-Client für diesen Rechner, signiert ihn und legt ihn auf den Pi,
# von wo die installierten Clients ihn als Update holen. Aufruf vom Repo-Wurzelordner:
#   scripts/release-sync-client.sh            # nur bauen und signieren (target/release/client-release)
#   scripts/release-sync-client.sh --pi       # zusätzlich auf den Pi legen
# Windows: in Git Bash, mit Inno Setup 6. macOS: mit den Xcode-Befehlszeilenwerkzeugen.
# Den privaten Schlüssel legt der erste Lauf an; er bleibt auf diesem Rechner und kommt nie ins Repo.
# Auf allen Rechnern, die Releases bauen, muss derselbe Schlüssel liegen.
set -euo pipefail
KEY=${DR_UPDATE_SIGNING_KEY:-$HOME/.drivereloaded/update-signing-key.pem}
PI=${PI:-swbr@100.73.91.22}

if [ ! -f "$KEY" ]; then
  mkdir -p "$(dirname "$KEY")"
  (umask 077 && openssl genpkey -algorithm ed25519 -out "$KEY")
  echo "Neuer Signaturschlüssel: $KEY (sichern, z. B. im Passwort-Manager)" >&2
fi
# Die letzten 32 Byte der DER-Form sind der rohe öffentliche Schlüssel.
PUBLIC=$(openssl pkey -in "$KEY" -pubout -outform DER | tail -c 32 | openssl base64 -A)
VERSION=$(cargo pkgid -p drivereloaded-sync-app | sed 's/.*[#@]//')

DR_UPDATE_KEY=$PUBLIC cargo build --release -p drivereloaded-sync-app
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*)
    PLATFORM=windows-x86_64
    APP_VERSION=$VERSION "/c/Program Files (x86)/Inno Setup 6/ISCC.exe" crates/sync-app/packaging/windows.iss
    BUILT=target/release/DriveReloaded-Setup.exe
    FILE=DriveReloaded-Setup-$VERSION.exe ;;
  Darwin)
    PLATFORM=macos-$(uname -m | sed 's/arm64/aarch64/')
    app=target/release/DriveReloaded.app
    rm -rf "$app" && mkdir -p "$app/Contents/MacOS"
    cp target/release/drivereloaded-sync-app "$app/Contents/MacOS/DriveReloaded"
    sed "s/APP_VERSION/$VERSION/g" crates/sync-app/packaging/Info.plist > "$app/Contents/Info.plist"
    # shortcut: nur Ad-hoc-Signatur (Gatekeeper fragt beim ersten Start); mit Developer-ID-Zertifikat signieren und notarisieren.
    codesign --force --sign - "$app"
    BUILT=target/release/DriveReloaded-macOS.zip
    rm -f "$BUILT" && ditto -c -k --keepParent "$app" "$BUILT"
    FILE=DriveReloaded-macOS-$PLATFORM-$VERSION.zip ;;
  *) echo "Nur Windows (Git Bash) und macOS" >&2; exit 1 ;;
esac

OUT=target/release/client-release/$PLATFORM
rm -rf "$OUT" && mkdir -p "$OUT"
cp "$BUILT" "$OUT/$FILE"
# Die Signatur deckt die Version mit ab, damit keine alte Fassung als neue durchgeht.
{ printf '%s\n' "$VERSION"; cat "$OUT/$FILE"; } > "$OUT/signiert.tmp"
SIGNATURE=$(openssl pkeyutl -sign -inkey "$KEY" -rawin -in "$OUT/signiert.tmp" | openssl base64 -A)
rm "$OUT/signiert.tmp"
SHA256=$(openssl dgst -sha256 -r "$OUT/$FILE" | cut -d' ' -f1)
SIZE=$(wc -c < "$OUT/$FILE" | tr -d ' ')
printf '{"version":"%s","size":%s,"sha256":"%s","signature":"%s","file":"%s"}\n' \
  "$VERSION" "$SIZE" "$SHA256" "$SIGNATURE" "$FILE" > "$OUT/latest.json"
echo "Fertig: $OUT ($VERSION)"

[ "${1:-}" = --pi ] || exit 0
scp "$OUT/$FILE" "$OUT/latest.json" "$PI":/tmp/
ssh "$PI" "set -e
  DIR=/mnt/media/drive/client-releases/$PLATFORM
  sudo install -d -o drivereloaded -g drivereloaded -m 0700 /mnt/media/drive/client-releases \$DIR
  sudo install -o drivereloaded -g drivereloaded -m 0600 /tmp/$FILE \$DIR/
  # latest.json zuletzt und per Umbenennen: Clients sehen nie eine Version ohne Datei.
  sudo install -o drivereloaded -g drivereloaded -m 0600 /tmp/latest.json \$DIR/latest.json.neu
  sudo mv \$DIR/latest.json.neu \$DIR/latest.json
  # Nur die aktuelle und die vorige Datei behalten.
  sudo ls -1t \$DIR | grep -v '^latest\.json' | tail -n +3 | while read -r old; do sudo rm -f \"\$DIR/\$old\"; done
  rm -f /tmp/$FILE /tmp/latest.json
  sudo ls -l \$DIR"
