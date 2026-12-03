#!/usr/bin/env bash
# Phase 0 auf dem Pi: SMART-Überwachung für die USB-Platte, langer Selbsttest, Samba-Gastzugriff aus.
# Aufruf (z. B. vom MacBook über Tailscale): ssh swbr@raspberrypi 'bash -s' < scripts/phase0-pi.sh
# Legt vorher Sicherungen *.bak-<Zeit> der beiden Konfigurationsdateien an.
set -euo pipefail
TS=$(date +%Y%m%d-%H%M)
DISK=/dev/disk/by-id/wwn-0x50014ee26c696802   # WD Red Plus WD100EFGX, aktuell /dev/sdb

# smartd: Debian-DEVICESCAN durch feste Zeile für die USB-Platte ersetzen
sudo cp /etc/smartd.conf "/etc/smartd.conf.bak-$TS"
sudo sed -i 's/^DEVICESCAN/#DEVICESCAN/' /etc/smartd.conf
grep -q "$DISK" /etc/smartd.conf || sudo tee -a /etc/smartd.conf >/dev/null <<EOF
# DriveReloaded: Kurztest täglich 02:00, Langtest am 1. des Monats 03:00, Warnung ab 45 °C, kritisch ab 50 °C
$DISK -d sat -a -o on -S on -s (S/../.././02|L/../01/./03) -W 4,45,50 -m root -M exec /usr/share/smartmontools/smartd-runner
EOF
sudo systemctl restart smartmontools
systemctl is-active smartmontools

# ersten langen Selbsttest starten (ca. 13 h, Platte bleibt nutzbar)
sudo smartctl -d sat -t long "$DISK" | grep -iE 'test will complete|aborted' || true

# Samba: Gastzugriff auf die Freigabe [Documents] abschalten (betrifft nur diese Sektion)
sudo cp /etc/samba/smb.conf "/etc/samba/smb.conf.bak-$TS"
sudo sed -i '/^\[Documents\]/,/^\[/{s/^guest ok = yes/guest ok = no/;s/^public = yes/public = no/}' /etc/samba/smb.conf
testparm -s --section-name=Documents 2>/dev/null
sudo smbcontrol smbd reload-config && echo "Samba neu geladen, bestehende Verbindungen bleiben"
