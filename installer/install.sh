#!/usr/bin/env bash
# Richtet DriveReloaded auf einem Linux-Rechner ein (Debian, Ubuntu, Pi OS; arm64 oder x86_64):
# Speicherort wählen, Dienst einrichten, HTTPS im Heimnetz unter https://<rechner>.local, erster Admin-Link.
#   sudo bash install.sh --paket drivereloaded-<arch>.tar.gz
# Ohne Menü (Tests): DR_ORDNER=<einhängepunkt> sudo -E bash install.sh --paket …  (formatiert nie)
# Nochmal ausführen ist sicher: bestehende Einstellungen aus /etc/drivereloaded/install.conf bleiben.
set -euo pipefail
# Sonst würden Fehler in $(…) still übergangen, etwa beim Formatieren in speicher_waehlen
shopt -s inherit_errexit

CONF=/etc/drivereloaded/install.conf
OPT=/opt/drivereloaded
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
  for port in 80 443 8080; do
    belegt=$(ss -Hltnp "sport = :$port" | grep -v -e '"caddy"' -e '"drivereloaded-' || true)
    [ -z "$belegt" ] || fehler "Port $port ist schon von einem anderen Programm belegt: $belegt"
  done
}

pakete_installieren() {
  info "Pakete installieren (caddy, avahi-daemon, sqlite3, whiptail)"
  DEBIAN_FRONTEND=noninteractive apt-get update -qq
  DEBIAN_FRONTEND=noninteractive apt-get install -y -qq caddy avahi-daemon sqlite3 whiptail curl iproute2 >/dev/null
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

# Paket: drivereloaded-server, drivereloaded-mcp, web/, deploy/*.service
programme_installieren() {
  local paket=$1 tmp
  tmp=$(mktemp -d)
  tar -C "$tmp" -xzf "$paket"
  [ -x "$tmp/drivereloaded-server" ] && [ -f "$tmp/web/index.html" ] || fehler "Paket $paket unvollständig"
  install -d "$OPT/web"
  install -m 755 "$tmp/drivereloaded-server" "$tmp/drivereloaded-mcp" "$OPT/"
  rm -rf "${OPT:?}/web" && cp -r "$tmp/web" "$OPT/web"
  install -d "$OPT/deploy" && install -m 644 "$tmp"/deploy/*.service "$OPT/deploy/"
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
  local einh=$1 daten=$2 origin=$3
  sed -e "s#/mnt/media/drive#$daten#g" -e "s#^RequiresMountsFor=.*#RequiresMountsFor=$einh#" \
    "$OPT/deploy/drivereloaded.service" >/etc/systemd/system/drivereloaded.service
  grep -q "^DR_ORIGIN=" /etc/drivereloaded.env 2>/dev/null || echo "DR_ORIGIN=$origin" >/etc/drivereloaded.env
  systemctl daemon-reload
  systemctl enable -q drivereloaded
  systemctl restart drivereloaded
}

# HTTPS im Heimnetz: Caddy mit eigener Zertifizierungsstelle; das Wurzelzertifikat gibt es unter /zertifikat.
caddy_einrichten() {
  local host=$1 cf=/etc/caddy/Caddyfile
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
  fehler "DriveReloaded antwortet nicht, siehe: journalctl -u drivereloaded -u caddy"
}

admin_link() {
  journalctl -u drivereloaded --no-pager -o cat | grep -o 'https://[^ ]*/einladung/[A-Za-z0-9_-]*' | tail -1 || true
}

main() {
  local paket=""
  while [ $# -gt 0 ]; do
    case "$1" in --paket) paket=${2:?}; shift 2 ;; *) fehler "unbekannte Option $1" ;; esac
  done
  # shortcut: Download des Pakets folgt, sobald die Downloadquelle feststeht; bis dahin nur --paket
  [ -f "$paket" ] || fehler "Paket fehlt: --paket <datei.tar.gz>"
  pruefe_rechner
  # Vor apt prüfen, damit bei belegtem Port nichts installiert wird; ss fehlt nur auf Minimalsystemen
  if command -v ss >/dev/null; then pruefe_ports; fi
  pakete_installieren
  pruefe_ports

  local einh daten host origin neu=""
  if [ -f "$CONF" ]; then
    # shellcheck disable=SC1090
    . "$CONF"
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
  fi
  datenordner_anlegen "$daten"
  konten_sichern "$daten"
  programme_installieren "$paket"
  caddy_einrichten "$host"
  dienst_einrichten "$einh" "$daten" "$origin"
  install -d -m 755 /etc/drivereloaded
  printf 'einh=%q\ndaten=%q\nhost=%q\norigin=%q\n' "$einh" "$daten" "$host" "$origin" >"$CONF"
  warte_auf_dienst "$host"

  # Der Server schreibt den Link nur beim allerersten Start ins Journal
  local link=""
  [ -z "$neu" ] || link=$(admin_link)
  echo
  echo "DriveReloaded läuft: $origin"
  echo "Zertifikat für deine Geräte: http://$host/zertifikat"
  if [ -n "$link" ]; then echo "Erstes Konto anlegen (24 h gültig, einmal): $link"; fi
  if [ -t 1 ] && [ -z "${DR_ORDNER:-}" ]; then
    hinweis "DriveReloaded läuft unter $origin.\n\nZuerst auf jedem Gerät das Zertifikat von http://$host/zertifikat installieren.\n${link:+\nErstes Konto anlegen:\n$link}"
  fi
}

# Nur ausführen, wenn direkt gestartet (Tests laden die Funktionen per source)
if [ "${BASH_SOURCE[0]}" = "$0" ]; then main "$@"; fi
