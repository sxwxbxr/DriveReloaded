#!/usr/bin/env bash
# Richtet DriveReloaded auf einem Linux-Rechner ein (Debian, Ubuntu, Pi OS; arm64 oder x86_64):
# Speicherort wählen, Dienst einrichten, HTTPS im Heimnetz unter https://<rechner>.local, erster Admin-Link.
#   sudo bash install.sh   (lädt das neueste Paket; auch für Updates, mit Rückfall auf die alte Version)
#   sudo bash install.sh --paket drivereloaded-<arch>.tar.gz   (eigenes Paket, z. B. aus installer/paket.sh)
#   sudo bash /opt/drivereloaded/install.sh --entfernen          (Daten bleiben)
#   sudo bash install.sh --daten-loeschen <datenordner>         (erst nach --entfernen, mit Abtippen)
# Ohne Menü (Tests): DR_ORDNER=<einhängepunkt> sudo -E bash install.sh --paket …  (formatiert nie)
# Nochmal ausführen ist sicher: bestehende Einstellungen aus /etc/drivereloaded/install.conf bleiben.
set -euo pipefail
# Sonst würden Fehler in $(…) still übergangen, etwa beim Formatieren in speicher_waehlen
shopt -s inherit_errexit

CONF=/etc/drivereloaded/install.conf
OPT=/opt/drivereloaded
ENTFERNT=/var/lib/drivereloaded/entfernt-daten
QUELLE=${DR_QUELLE:-https://github.com/sxwxbxr/DriveReloaded/releases/latest/download}
CA_DIR=/var/lib/caddy/.local/share/caddy/pki/authorities/local
TITEL="DriveReloaded einrichten"

fehler() { echo "Fehler: $*" >&2; exit 1; }
info() { echo "› $*" >&2; }

# --- Menüs (whiptail); ohne Terminal nur über DR_ORDNER ---
menue() { whiptail --title "$TITEL" --menu "$1" 20 78 10 "${@:2}" 3>&1 1>&2 2>&3; }
eingabe() { whiptail --title "$TITEL" --inputbox "$1" 12 78 "${2:-}" 3>&1 1>&2 2>&3; }
hinweis() { whiptail --title "$TITEL" --msgbox "$1" 14 78; }

pruefe_rechner() {
  [ "$(id -u)" = 0 ] || fehler "bitte mit sudo starten"
  [ -f /etc/debian_version ] || fehler "nur Debian, Ubuntu und Raspberry Pi OS werden unterstützt"
  [ -d /run/systemd/system ] || fehler "systemd fehlt"
  case "$(uname -m)" in aarch64 | x86_64) ;; *) fehler "Prozessor $(uname -m) wird nicht unterstützt (nur arm64, x86_64)" ;; esac
}

# 80/443 darf nur Caddy belegen, 8080 nur unser Dienst
pruefe_ports() {
  local port belegt
  for port in "$@"; do
    belegt=$(ss -Hltnp "sport = :$port" | grep -v -e '"caddy"' -e '"drivereloaded-' || true)
    [ -z "$belegt" ] || fehler "Port $port ist schon von einem anderen Programm belegt: $belegt"
  done
}

pakete_installieren() {
  info "Pakete installieren (caddy, avahi-daemon, sqlite3, whiptail)"
  DEBIAN_FRONTEND=noninteractive apt-get update -qq
  DEBIAN_FRONTEND=noninteractive apt-get install -y -qq caddy avahi-daemon sqlite3 whiptail curl iproute2 >/dev/null
  # Verkündet <rechner>.local im Heimnetz; läuft nicht überall von selbst an
  systemctl enable -q --now avahi-daemon
}

# Dateisysteme, die dauerhaft eingebunden sind (fstab oder /) und Unix-Rechte kennen.
# shortcut: Platten, die nur der Desktop automatisch einbindet (/media/…), fehlen in der Liste; bei Bedarf über fstab nachrüsten
eingebundene_platten() {
  findmnt -rnD -o TARGET,FSTYPE,SIZE,AVAIL | while read -r ziel typ groesse frei; do
    case "$typ" in ext4 | xfs | btrfs) ;; *) continue ;; esac
    case "$ziel" in /boot* | /snap/* | /var/lib/docker*) continue ;; esac
    if [ "$ziel" = / ] || findmnt -rns --fstab -o TARGET "$ziel" >/dev/null; then
      printf '%s\t%s %s, %s frei\n' "$ziel" "$typ" "$groesse" "$frei"
    fi
  done
}

# Hat ein Gerät keinerlei Spuren von Daten? Im Zweifel nein: jeder Fehler beim Prüfen gilt als „nicht leer“.
ist_leer() {
  local dev=$1 bytes rc=0 ausgabe
  bytes=$(blockdev --getsize64 "$dev") && [ "$bytes" -gt $((16 << 20)) ] || return 1
  ausgabe=$(wipefs -n "$dev" 2>/dev/null) && [ -z "$ausgabe" ] || return 1
  # Fehlt nur die Partitionstabelle (diskpart clean, kaputte GPT), steht das Dateisystem meist ab 1 MiB.
  # blkid: 2 heisst „nichts gefunden“, alles andere (auch Fehler) schliesst aus
  blkid -p -O 1048576 "$dev" >/dev/null 2>&1 || rc=$?
  [ "$rc" = 2 ] || return 1
  # Neue Platten sind genullt; Daten am Anfang oder Ende (Backup-GPT, Verschlüsselung) schliessen aus
  cmp -s -n $((16 << 20)) /dev/zero "$dev" || return 1
  dd if="$dev" iflag=skip_bytes skip=$((bytes - (1 << 20))) bs=1M count=1 status=none | cmp -s -n $((1 << 20)) /dev/zero -
}

# Ganze Platten ohne Partitionen, nicht in Benutzung und ohne Spuren von Daten: nur die dürfen formatiert werden.
leere_platten() {
  local root_disk
  root_disk=$(lsblk -npo PKNAME "$(findmnt -nvo SOURCE /)" 2>/dev/null || true)
  lsblk -dnpo NAME,TYPE,RO | while read -r name typ ro; do
    [ "$typ" = disk ] && [ "$ro" = 0 ] && [ "$name" != "$root_disk" ] || continue
    case "$name" in /dev/zram* | /dev/ram*) continue ;; esac
    [ "$(lsblk -npo NAME "$name" | wc -l)" = 1 ] || continue
    [ -z "$(lsblk -dno FSTYPE,PTTYPE "$name" | tr -d ' ')" ] || continue
    [ -z "$(ls -A "/sys/block/${name#/dev/}/holders" 2>/dev/null)" ] || continue
    ! grep -q "^$name " /proc/swaps || continue
    ist_leer "$name" || continue
    printf '%s\t%s %s\n' "$name" "$(lsblk -dno SIZE "$name" | tr -d ' ')" "$(lsblk -dno MODEL "$name" | sed 's/ *$//')"
  done
}

# Formatiert eine leere Platte als ext4 und bindet sie per UUID unter /srv/drivereloaded-platte[-n] ein.
formatieren() {
  local disk=$1 ziel=/srv/drivereloaded-platte part uuid n=2
  # Ein früherer, abgebrochener Lauf kann den Namen schon in fstab belegt haben: nie überschreiben
  while findmnt -rns --fstab "$ziel" >/dev/null || mountpoint -q "$ziel"; do ziel=/srv/drivereloaded-platte-$n; n=$((n + 1)); done
  # Nochmal prüfen, die Liste kann veraltet sein
  leere_platten | cut -f1 | grep -qx "$disk" || fehler "$disk ist nicht mehr leer, Abbruch"
  [ "$(eingabe "ALLE Daten auf $disk gehen verloren. Zur Bestätigung den Namen $disk abtippen:")" = "$disk" ] ||
    fehler "Bestätigung falsch, nichts formatiert"
  info "Formatiere $disk"
  # Läuft in $(…): stdout trägt nur den Einhängepunkt, alle Werkzeugmeldungen nach stderr
  echo 'type=linux' | sfdisk -q --label gpt "$disk" >&2
  # udev legt den Partitionsknoten an; ohne udev (Container) macht sfdisk das selbst
  if command -v udevadm >/dev/null; then udevadm settle >&2; fi
  # Kernel-Namensregel: sdb → sdb1, nvme0n1/mmcblk0/loop0 → …p1
  case "$disk" in *[0-9]) part=${disk}p1 ;; *) part=${disk}1 ;; esac
  [ -b "$part" ] || fehler "Partition auf $disk nicht gefunden, nichts weiter geändert"
  mkfs.ext4 -q -L drivereloaded "$part" >&2
  uuid=$(blkid -s UUID -o value "$part")
  mkdir -p "$ziel"
  # nofail: ein fehlender Datenträger hält den Bootvorgang nicht auf; der Dienst startet dann nicht (RequiresMountsFor)
  echo "UUID=$uuid $ziel ext4 defaults,nofail 0 2" >>/etc/fstab
  systemctl daemon-reload >&2
  mount "$ziel" >&2
  echo "$ziel"
}

# Gibt den Einhängepunkt zurück; der Datenordner ist immer <einhängepunkt>/drivereloaded.
speicher_waehlen() {
  if [ -n "${DR_ORDNER:-}" ]; then findmnt -nvo TARGET --target "$DR_ORDNER"; return; fi
  local eintraege=() wahl
  while IFS=$'\t' read -r k t; do eintraege+=("$k" "$t"); done < <(eingebundene_platten)
  while IFS=$'\t' read -r k t; do eintraege+=("$k" "leer, $t, wird formatiert"); done < <(leere_platten)
  [ ${#eintraege[@]} -gt 0 ] || fehler "keine geeignete Platte gefunden: nötig ist ext4, xfs oder btrfs, dauerhaft eingebunden (fstab), oder eine leere Platte"
  wahl=$(menue "Wo sollen die Dateien liegen? Auf bestehenden Platten entsteht nur ein eigener Ordner drivereloaded, vorhandene Daten bleiben unberührt." "${eintraege[@]}") ||
    fehler "abgebrochen"
  case "$wahl" in /dev/*) formatieren "$wahl" ;; *) echo "$wahl" ;; esac
}

# Legt den Datenordner an; nie in einen fremden, gefüllten Ordner schreiben.
datenordner_anlegen() {
  local daten=$1
  id drivereloaded >/dev/null 2>&1 ||
    useradd --system --user-group --no-create-home --shell /usr/sbin/nologin drivereloaded
  if [ -d "$daten" ] && [ "$(stat -c %U "$daten")" != drivereloaded ] && [ -n "$(ls -A "$daten")" ]; then
    fehler "$daten existiert schon mit fremdem Inhalt, Abbruch"
  fi
  install -d -o drivereloaded -g drivereloaded -m 0700 "$daten"
}

# Paket: drivereloaded-server, drivereloaded-mcp, check.sh, web/, deploy/ (Units aus dem Repo)
programme_installieren() {
  local paket=$1 tmp
  tmp=$(mktemp -d)
  tar -C "$tmp" -xzf "$paket"
  [ -x "$tmp/drivereloaded-server" ] && [ -f "$tmp/web/index.html" ] && [ -f "$tmp/check.sh" ] || fehler "Paket $paket unvollständig"
  install -d "$OPT/web"
  install -m 755 "$tmp/drivereloaded-server" "$tmp/drivereloaded-mcp" "$tmp/check.sh" "$OPT/"
  rm -rf "${OPT:?}/web" && cp -r "$tmp/web" "$OPT/web"
  install -d "$OPT/deploy" && install -m 644 "$tmp"/deploy/*.service "$tmp"/deploy/*.timer "$tmp"/deploy/*.path "$tmp"/deploy/*.sh "$OPT/deploy/"
  rm -rf "$tmp"
}

# Konten sichern, bevor ein neues Binary sie migriert; nur die letzten 2 Sicherungen bleiben.
konten_sichern() {
  local db=$1/meta/accounts.db bak
  [ -f "$db" ] || return 0
  bak=$db.bak-$(date +%Y%m%d-%H%M%S)
  runuser -u drivereloaded -- sqlite3 "$db" ".backup $bak"
  [ "$(runuser -u drivereloaded -- sqlite3 "$bak" 'pragma integrity_check')" = ok ] || fehler "Sicherung $bak defekt, Abbruch"
  find "$1/meta" -maxdepth 1 -name 'accounts.db.bak-*' | sort | head -n -2 | xargs -r rm -f
}

# Die Unit aus dem Repo, nur Datenpfad und Einhängepunkt angepasst
dienst_einrichten() {
  local einh=$1 daten=$2 origin=$3 smart=$4 backup=$5 streichen=()
  # Nicht Eingerichtetes nicht in die Unit: dann meldet die Verwaltung „nicht eingerichtet“ statt eines Alarms
  [ -n "$smart" ] || streichen+=(-e '/^Environment=DR_SMART_/d')
  [ -n "$backup" ] || streichen+=(-e '/^Environment=DR_BACKUP_JSON/d')
  sed -e "s#/mnt/media/drive#$daten#g" -e "s#^RequiresMountsFor=.*#RequiresMountsFor=$einh#" "${streichen[@]}" \
    "$OPT/deploy/drivereloaded.service" >/etc/systemd/system/drivereloaded.service
  grep -q "^DR_ORIGIN=" /etc/drivereloaded.env 2>/dev/null || echo "DR_ORIGIN=$origin" >/etc/drivereloaded.env
  systemctl daemon-reload
  systemctl enable -q drivereloaded
  systemctl restart drivereloaded
}

# HTTPS im Heimnetz: Caddy mit eigener Zertifizierungsstelle; das Wurzelzertifikat gibt es unter /zertifikat.
caddy_einrichten() {
  local host=$1 mcp=$2 cf=/etc/caddy/Caddyfile mcp_route=""
  if [ "$mcp" = 1 ]; then mcp_route=$'\treverse_proxy /mcp* 127.0.0.1:8091'; fi
  cat >/etc/caddy/drivereloaded.caddy <<EOF
(dr_zertifikat) {
	handle /zertifikat {
		root * $CA_DIR
		rewrite * /root.crt
		header Content-Disposition "attachment; filename=DriveReloaded-Zertifikat.crt"
		file_server
	}
}
# Zertifikat auch über http, damit Geräte es vor dem Vertrauen ohne Warnung laden können
http://$host {
	import dr_zertifikat
	handle {
		redir https://{host}{uri}
	}
}
https://$host {
	tls internal
	import dr_zertifikat
$mcp_route
	reverse_proxy 127.0.0.1:8080
}
EOF
  local bak=""
  if ! grep -qx 'import /etc/caddy/drivereloaded.caddy' "$cf"; then
    bak=$cf.bak-$(date +%Y%m%d-%H%M%S)
    cp "$cf" "$bak"
    # Die Beispielseite des Pakets belegt :80 und würde mit unserer Seite kollidieren
    if grep -q '^:80 {' "$cf" && grep -q 'root \* /usr/share/caddy' "$cf"; then : >"$cf"; fi
    echo 'import /etc/caddy/drivereloaded.caddy' >>"$cf"
  fi
  if ! caddy validate --adapter caddyfile --config "$cf" >/dev/null 2>&1; then
    # Die bisherige Konfiguration zurück, damit andere Seiten auf diesem Caddy weiterlaufen
    if [ -n "$bak" ]; then cp "$bak" "$cf"; fi
    fehler "Caddy-Konfiguration ungültig, $cf unverändert gelassen"
  fi
  systemctl enable -q caddy && systemctl reload-or-restart caddy
}

warte_auf_dienst() {
  local host=$1
  # Start dauert auf langsamen Platten bis ~15 s (SQLite-fsyncs)
  for _ in $(seq 60); do
    curl -fsS --cacert "$CA_DIR/root.crt" --resolve "$host:443:127.0.0.1" "https://$host/api/health" >/dev/null 2>&1 && return
    sleep 1
  done
  return 1
}

# Alte Version zurück, wenn die neue nicht hochkommt. Datenbanken bleiben, wie sie sind:
# ein Rückspielen der Sicherung würde Änderungen seit dem Start verwerfen.
zurueck_zur_alten_version() {
  local host=$1
  [ -d "$OPT.vorher" ] || fehler "DriveReloaded antwortet nicht, siehe: journalctl -u drivereloaded -u caddy"
  info "Neue Version startet nicht, alte Version wird wieder eingesetzt"
  rm -rf "$OPT" && mv "$OPT.vorher" "$OPT"
  systemctl restart drivereloaded
  systemctl try-restart drivereloaded-mcp
  warte_auf_dienst "$host" ||
    fehler "auch die alte Version startet nicht. Kontensicherungen: $daten/meta/accounts.db.bak-*; Log: journalctl -u drivereloaded"
  fehler "Update fehlgeschlagen, die alte Version läuft wieder. Log: journalctl -u drivereloaded"
}

# Programme, Dienst und Caddy-Teil entfernen. Daten, Konten und der Dienstnutzer bleiben.
entfernen() {
  [ -f "$CONF" ] || fehler "keine Einrichtung gefunden ($CONF fehlt)"
  # shellcheck disable=SC1090
  . "$CONF"
  if [ -z "${DR_JA:-}" ]; then
    whiptail --title "$TITEL" --yesno "DriveReloaded entfernen?\n\nDie Daten in $daten bleiben erhalten." 12 78 || fehler "abgebrochen"
  fi
  systemctl disable -q --now drivereloaded drivereloaded-mcp drivereloaded-smart.timer drivereloaded-smart-test.path drivereloaded-backup.timer 2>/dev/null || true
  rm -f /etc/systemd/system/drivereloaded{,-mcp,-smart,-smart-test,-backup}.service /usr/local/sbin/drivereloaded-backup \
    /etc/systemd/system/drivereloaded-{smart,backup}.timer /etc/systemd/system/drivereloaded-smart-test.path
  systemctl daemon-reload
  sed -i '\#^import /etc/caddy/drivereloaded.caddy$#d' /etc/caddy/Caddyfile
  rm -f /etc/caddy/drivereloaded.caddy
  # Leere Konfiguration lädt Caddy nicht; dann diente Caddy nur uns und wird abgeschaltet
  if grep -q '[^[:space:]]' /etc/caddy/Caddyfile; then systemctl reload-or-restart caddy; else systemctl disable -q --now caddy; fi
  rm -rf "$OPT" "$OPT.vorher" /etc/drivereloaded.env "$CONF"
  # Nur genau dieser Ordner darf später mit --daten-loeschen weg
  install -d -m 700 "$(dirname "$ENTFERNT")" && (umask 077 && echo "$daten" >"$ENTFERNT")
  echo "DriveReloaded ist entfernt. Deine Daten liegen weiter in $daten."
  if [ -f /etc/drivereloaded/restic.env ]; then echo "Zugang und Schlüssel der Sicherung bleiben in /etc/drivereloaded/restic.env."; fi
  echo "Erst wenn du sie wirklich nicht mehr brauchst: sudo bash install.sh --daten-loeschen $daten"
}

# Löscht einen Datenordner endgültig: nur den, den --entfernen hinterlassen hat, ohne Umwege über Links, nur nach Abtippen.
daten_loeschen() {
  local pfad=${1:?Pfad fehlt} gemerkt
  [ ! -f "$CONF" ] || fehler "DriveReloaded ist noch eingerichtet, zuerst --entfernen"
  gemerkt=$(cat "$ENTFERNT" 2>/dev/null) || fehler "kein entfernter Datenordner bekannt, nichts gelöscht"
  # Genau der gemerkte Pfad, ohne Link irgendwo im Pfad (realpath gleich Eingabe) und mit unserer Kontendatenbank
  [ "$pfad" = "$gemerkt" ] && [ "$(realpath -e "$pfad" 2>/dev/null)" = "$pfad" ] && [ ! -L "$pfad" ] &&
    [ "$(basename "$pfad")" = drivereloaded ] && [ "$(stat -c %U "$pfad")" = drivereloaded ] && [ -f "$pfad/meta/accounts.db" ] ||
    fehler "$pfad ist nicht der Datenordner der entfernten Einrichtung ($gemerkt), nichts gelöscht"
  local antwort=${DR_BESTAETIGUNG:-}
  [ -n "$antwort" ] || antwort=$(eingabe "ALLE Dateien aller Nutzer in $pfad werden endgültig gelöscht. Zur Bestätigung den Pfad abtippen:")
  [ "$antwort" = "$pfad" ] || fehler "Bestätigung falsch, nichts gelöscht"
  rm -rf --one-file-system "$pfad"
  rm -f "$ENTFERNT"
  # Verwaiste UID bei eventuell übrig gebliebenen Dateien ist harmlos
  userdel drivereloaded 2>/dev/null || true
  echo "$pfad ist gelöscht."
}

admin_link() {
  journalctl -u drivereloaded --no-pager -o cat | grep -o 'https://[^ ]*/einladung/[A-Za-z0-9_-]*' | tail -1 || true
}

# Platte unter dem Datenordner als stabiler Name und smartctl-Typ ("" oder "-d sat"); leer, wenn SMART dort nicht geht
smart_geraet() {
  local einh=$1 src disk id typ rc
  src=$(findmnt -nvo SOURCE --target "$einh") || return 0
  disk=$(lsblk -npo PKNAME "$src" 2>/dev/null | head -1 || true)
  disk=${disk:-$src}
  [ -b "$disk" ] || return 0
  # sdX kann beim Booten wechseln; wwn- ist am stabilsten
  for id in /dev/disk/by-id/wwn-* /dev/disk/by-id/ata-* /dev/disk/by-id/nvme-* /dev/disk/by-id/usb-*; do
    [ -e "$id" ] && [ "$(readlink -f "$id")" = "$disk" ] && break
    id=""
  done
  [ -n "$id" ] || return 0
  for typ in "" "-d sat"; do
    rc=0
    # shellcheck disable=SC2086
    smartctl -i $typ "$id" >/dev/null 2>&1 || rc=$?
    # Bits 0/1: Aufruf falsch oder Gerät nicht lesbar; höhere Bits sind Plattenwarnungen, kein Hindernis
    if [ $((rc & 3)) = 0 ]; then echo "$id|$typ"; return 0; fi
  done
}

extras_waehlen() {
  local einh=$1 wahl
  apt-get install -y -qq smartmontools >/dev/null
  smart=$(smart_geraet "$einh")
  if [ -n "${DR_ORDNER:-}" ]; then
    mcp=${DR_MCP:-1}
    [ "${DR_SMART:-1}" = 1 ] || smart=""
    return
  fi
  local liste=(mcp "KI-Zugang (MCP) für Claude, ChatGPT und andere" ON)
  if [ -n "$smart" ]; then liste+=(smart "Plattenüberwachung (SMART), Anzeige in der Verwaltung" ON); fi
  wahl=$(whiptail --title "$TITEL" --checklist "Zusätzliche Teile (Leertaste wählt ab):" 14 78 4 "${liste[@]}" 3>&1 1>&2 2>&3) || fehler "abgebrochen"
  if [[ "$wahl" == *'"mcp"'* ]]; then mcp=1; else mcp=0; fi
  [[ "$wahl" == *'"smart"'* ]] || smart=""
}

# Platte (bzw. Quelle ohne Partitionen) unter einem Pfad
platte_von() {
  local src disk
  src=$(findmnt -nvo SOURCE --target "$1")
  disk=$(lsblk -npo PKNAME "$src" 2>/dev/null | head -1 || true)
  echo "${disk:-$src}"
}

# Sicherungsziel: leer, Ordner auf einer anderen Platte oder rest-server (rest:http…)
backup_waehlen() {
  local daten=$1 wahl ziel=""
  if [ -n "${DR_ORDNER:-}" ]; then
    ziel=${DR_BACKUP:-}
  else
    wahl=$(menue "Sicherung der Daten (stündlich, verschlüsselt mit restic):" keine "Keine Sicherung" \
      platte "Ordner auf einer anderen Platte" server "Anderer Rechner mit rest-server") || fehler "abgebrochen"
    case "$wahl" in
      platte) ziel=$(eingabe "Ordner auf einer anderen, dauerhaft eingebundenen Platte:" /mnt/sicherung) || fehler "abgebrochen" ;;
      server) ziel=$(eingabe "Adresse des rest-servers:" "rest:http://nutzer:passwort@rechner.local:8000/drivereloaded") || fehler "abgebrochen" ;;
    esac
  fi
  case "$ziel" in
    "") ;;
    rest:http://* | rest:https://*) [[ "$ziel" =~ ^[^[:space:]]+$ ]] || fehler "Adresse $ziel enthält Leerzeichen" ;;
    /*)
      [ -d "$ziel" ] || fehler "Ordner $ziel gibt es nicht"
      # Auf derselben Platte wäre die Sicherung mit den Daten zusammen weg
      [ "$(platte_von "$ziel")" != "$(platte_von "$daten")" ] || fehler "$ziel liegt auf derselben Platte wie die Daten, bitte eine andere wählen" ;;
    *) fehler "Sicherungsziel $ziel unbekannt (Ordner oder rest:http://…)" ;;
  esac
  echo "$ziel"
}

mcp_einrichten() {
  if [ "$1" = 1 ]; then
    # Belegt ein anderes Programm den Port, startet MCP endlos neu und niemand merkt es
    pruefe_ports 8091
    install -m 644 "$OPT/deploy/drivereloaded-mcp.service" /etc/systemd/system/
    systemctl daemon-reload
    systemctl enable -q drivereloaded-mcp && systemctl restart drivereloaded-mcp
  elif [ -f /etc/systemd/system/drivereloaded-mcp.service ]; then
    systemctl disable -q --now drivereloaded-mcp
    rm -f /etc/systemd/system/drivereloaded-mcp.service
  fi
}

# Die SMART-Units aus dem Repo, nur Platte und Typ angepasst (dort steht Seyas Pi-Platte)
smart_einrichten() {
  local id=${1%%|*} typ=${1#*|} u
  if [ -z "$1" ]; then
    # abgewählt: Reste eines früheren Laufs entfernen
    systemctl disable -q --now drivereloaded-smart.timer drivereloaded-smart-test.path 2>/dev/null || true
    rm -f /etc/systemd/system/drivereloaded-smart{,-test}.service /etc/systemd/system/drivereloaded-smart.timer \
      /etc/systemd/system/drivereloaded-smart-test.path
    return 0
  fi
  for u in drivereloaded-smart.service drivereloaded-smart.timer drivereloaded-smart-test.service drivereloaded-smart-test.path; do
    sed -e "s#/dev/disk/by-id/wwn-0x50014ee26c696802#$id#g" -e "s#-d sat #${typ:+$typ }#g" "$OPT/deploy/$u" >"/etc/systemd/system/$u"
  done
  systemctl daemon-reload
  systemctl enable -q --now drivereloaded-smart.timer drivereloaded-smart-test.path
  systemctl start drivereloaded-smart.service
}

# Gibt den Schlüssel der Sicherung aus; der bleibt bei Updates und --entfernen erhalten
backup_einrichten() {
  local daten=$1 ziel=$2 neu=$3 env=/etc/drivereloaded/restic.env repo host="" pw=""
  [ -n "$ziel" ] || return 0
  DEBIAN_FRONTEND=noninteractive apt-get install -y -qq restic >/dev/null
  if [[ "$ziel" == rest:* ]]; then
    repo=$ziel host=${ziel#rest:http*://} host=${host%%/*} host=${host##*@}
  else
    repo=$ziel/drivereloaded-sicherung
  fi
  # shellcheck source=/dev/null
  if [ -f "$env" ]; then pw=$(. "$env" && echo "${RESTIC_PASSWORD:-}"); fi
  pw=${pw:-$(head -c 24 /dev/urandom | base64)}
  install -d -m 755 /etc/drivereloaded
  (umask 077 && printf 'RESTIC_REPOSITORY=%q\nRESTIC_PASSWORD=%q\nRESTIC_HOST=%q\nDR_DATA_DIR=%q\nDR_BACKUP_HOST=%q\n' "$repo" "$pw" "$host" "$daten" "$(hostname -s)" >"$env")
  install -m 755 "$OPT/deploy/drivereloaded-backup.sh" /usr/local/sbin/drivereloaded-backup
  install -m 644 "$OPT/deploy/drivereloaded-backup.service" "$OPT/deploy/drivereloaded-backup.timer" /etc/systemd/system/
  # shellcheck source=/dev/null
  # Anlegen nur beim ersten Mal: bei einem Update fehlt die Platte vielleicht gerade, dann nicht auf der Systemplatte anlegen
  if [ -n "$neu" ] && ! (set -a && . "$env" && { restic cat config >/dev/null 2>&1 || restic init >/dev/null 2>&1; }); then
    # Ein ausgeschalteter Rechner holt das später nach; ein Ordner muss sofort gehen
    [ -n "$host" ] || fehler "Sicherung in $repo lässt sich nicht anlegen"
    info "$host ist gerade nicht erreichbar, die Sicherung versucht es stündlich weiter"
  fi
  systemctl daemon-reload
  systemctl enable -q --now drivereloaded-backup.timer
  echo "$pw"
}

# Neuestes Paket für diesen Prozessor von GitHub Releases, mit Prüfsumme gegen Übertragungsfehler
# shortcut: Prüfsumme kommt aus derselben Quelle, schützt nicht gegen Fälschung; bei Bedarf Ed25519-Signatur wie beim Sync-Client
paket_laden() {
  local name tmp
  name=drivereloaded-$(uname -m).tar.gz
  tmp=$(mktemp -d)
  info "Lade $name"
  if ! curl -fsSL -o "$tmp/$name" "$QUELLE/$name" || ! curl -fsSL -o "$tmp/$name.sha256" "$QUELLE/$name.sha256"; then
    rm -rf "$tmp"; fehler "Download von $QUELLE fehlgeschlagen"
  fi
  (cd "$tmp" && sha256sum -c --quiet "$name.sha256" >&2) || { rm -rf "$tmp"; fehler "Paket beschädigt (Prüfsumme falsch)"; }
  echo "$tmp/$name"
}

main() {
  local paket=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --paket) paket=${2:?}; shift 2 ;;
      --entfernen) pruefe_rechner; entfernen; return ;;
      --daten-loeschen) pruefe_rechner; daten_loeschen "${2:-}"; return ;;
      *) fehler "unbekannte Option $1" ;;
    esac
  done
  [ -z "$paket" ] || [ -f "$paket" ] || fehler "Paket $paket nicht gefunden"
  pruefe_rechner
  # Vor apt prüfen, damit bei belegtem Port nichts installiert wird; ss fehlt nur auf Minimalsystemen
  if command -v ss >/dev/null; then pruefe_ports 80 443 8080; fi
  pakete_installieren
  local geladen=""
  if [ -z "$paket" ]; then paket=$(paket_laden) && geladen=1; fi
  pruefe_ports 80 443 8080

  local einh daten host origin neu="" mcp="" smart="" backup="" schluessel
  if [ -f "$CONF" ]; then
    # shellcheck disable=SC1090
    . "$CONF"
    # Fehlt ein Schalter (ältere Einrichtung), bleibt das Extra aus: ein Update schaltet nichts ungefragt ein
    mcp=${mcp:-0}
    info "Bestehende Einrichtung: Daten in $daten"
  else
    neu=1
    einh=$(speicher_waehlen)
    # Auf der Systemplatte unter /srv, sonst direkt auf der gewählten Platte
    if [ "$einh" = / ]; then daten=/srv/drivereloaded; else daten=$einh/drivereloaded; fi
    # Landet per sed in der Unit und in der Caddy-Konfiguration
    [[ "$daten" =~ ^/[A-Za-z0-9/_.-]+$ ]] || fehler "Pfad $daten enthält Sonderzeichen, bitte eine Platte mit einfachem Einhängepunkt wählen"
    host=$(hostname -s | tr '[:upper:]' '[:lower:]').local
    origin=https://$host
    extras_waehlen "$einh"
    backup=$(backup_waehlen "$daten")
  fi
  datenordner_anlegen "$daten"
  konten_sichern "$daten"
  # Alte Version aufheben, falls die neue nicht startet
  rm -rf "$OPT.vorher"
  if [ -d "$OPT" ]; then cp -a "$OPT" "$OPT.vorher"; fi
  programme_installieren "$paket"
  if [ -n "$geladen" ]; then rm -rf "$(dirname "$paket")"; fi
  # Für späteres --entfernen; nicht beim Lauf aus /opt selbst oder per Pipe
  if [ -f "$0" ] && ! [ "$0" -ef "$OPT/install.sh" ]; then install -m 755 "$0" "$OPT/install.sh"; fi
  caddy_einrichten "$host" "$mcp"
  dienst_einrichten "$einh" "$daten" "$origin" "$smart" "$backup"
  mcp_einrichten "$mcp"
  smart_einrichten "$smart"
  schluessel=$(backup_einrichten "$daten" "$backup" "$neu")
  install -d -m 755 /etc/drivereloaded
  # Nur root: backup kann die rest-server-Adresse mit Passwort enthalten
  (umask 077 && printf 'einh=%q\ndaten=%q\nhost=%q\norigin=%q\nmcp=%q\nsmart=%q\nbackup=%q\n' "$einh" "$daten" "$host" "$origin" "$mcp" "$smart" "$backup" >"$CONF") && chmod 600 "$CONF"
  warte_auf_dienst "$host" || zurueck_zur_alten_version "$host"
  rm -rf "$OPT.vorher"

  # Der Server schreibt den Link nur beim allerersten Start ins Journal
  local link=""
  [ -z "$neu" ] || link=$(admin_link)
  echo
  echo "DriveReloaded läuft: $origin"
  echo "Zertifikat für deine Geräte: http://$host/zertifikat"
  if [ -n "$link" ]; then echo "Erstes Konto anlegen (24 h gültig, einmal): $link"; fi
  # Nur beim ersten Mal zeigen; danach steht er in /etc/drivereloaded/restic.env
  [ -n "$neu" ] || schluessel=""
  if [ -n "$schluessel" ]; then echo "Schlüssel der Sicherung (ohne ihn keine Wiederherstellung, getrennt aufbewahren): $schluessel"; fi
  if [ -t 1 ] && [ -z "${DR_ORDNER:-}" ]; then
    hinweis "DriveReloaded läuft unter $origin.\n\nZuerst auf jedem Gerät das Zertifikat von http://$host/zertifikat installieren.\n${link:+\nErstes Konto anlegen:\n$link\n}${schluessel:+\nSchlüssel der Sicherung, getrennt aufbewahren:\n$schluessel}"
  fi
}

# Nur ausführen, wenn direkt gestartet (Tests laden die Funktionen per source)
if [ "${BASH_SOURCE[0]}" = "$0" ]; then main "$@"; fi
