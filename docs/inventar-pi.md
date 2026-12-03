# Inventar Raspberry Pi (Phase 0)

Stand: 3.12.2026, lesend erhoben per SSH vom Home-PC (`swbr@raspberrypi`, Tailscale 100.73.91.22, LAN 192.168.1.50).

## Hardware und System

| Punkt | Befund |
|---|---|
| Board | Raspberry Pi 5 Model B Rev 1.0, 8 GB RAM (ca. 6 GB verfügbar) |
| OS | Raspberry Pi OS / Debian 12 bookworm, aarch64, Kernel 6.12.62 |
| Systemmedium | 32-GB-SD-Karte, Root ext4 59 % belegt, Swap 200 MB voll |
| Strom/Temperatur | `get_throttled=0x0` (keine Unterspannung), 53 °C |
| Tailscale | 1.104.6 |

## Platte

| Punkt | Befund |
|---|---|
| Modell | WD Red Plus WD100EFGX-68CPLN0, 10 TB, 7200 rpm, FW 85.00B85 |
| Gehäuse | ASMedia ASM1153 USB-SATA, Treiber `uas`, 5 Gbit/s |
| Gerät | `/dev/sdb` (nicht sda), SMART per `smartctl -d sat` |
| Dateisystem | eine ext4-Partition, fstab per UUID `7cc9ce88-…` auf `/mnt/media`, `nofail` |
| Belegung | 5,4 TB von 9,1 TB, 3,3 TB frei |

Ordner auf `/mnt/media`: Downloads 2,5 TB, Shows 2,3 TB, Documents 554 GB (57 812 Dateien), Movies 155 GB, `.Trash-1000` 44 GB, Medal Clips 74 MB, EverydayExplainerData 87 MB, Anime (leer).

### SMART (3.12.2026)

Gesamturteil PASSED, Fehlerlog leer.

| Attribut | Rohwert |
|---|---|
| Power_On_Hours | 7 528 h (ca. 10 Monate) |
| Reallocated_Sector_Ct | 0 |
| Current_Pending_Sector | 0 |
| Offline_Uncorrectable | 0 |
| UDMA_CRC_Error_Count | 0 |
| Temperature | 34 °C (max. bisher ca. 40 °C laut Normwert) |
| Start_Stop / Load_Cycle | 2 725 / 2 724 |

Auffällig: Es wurde **noch nie ein Selbsttest** ausgeführt. smartctl meldet außerdem einen Prüfsummenfehler der Threshold-Struktur, das ist bei USB-Bridges harmlos und häufig.

`smartmontools` ist installiert und der Dienst läuft, aber mit der Debian-Standardkonfiguration (`DEVICESCAN … -m root`). Ob die USB-Platte darin erfasst wird, ist unklar, Selbsttests sind nicht geplant und Warnungen gehen an eine lokale Mail, die nirgends ankommt (kein Mailer installiert). `smartctl` liegt in `/usr/sbin` und ist daher nur mit sudo im PATH.

## Laufende Dienste

| Dienst | Port | Anmerkung |
|---|---|---|
| Plex | 32400 | systemd |
| Sonarr / Radarr / Prowlarr | 8989 / 7878 / 9696 | systemd |
| Transmission | 9091, 51413 | systemd |
| Samba | 139, 445 | siehe unten |
| Caddy | 80 (HTTP), Admin 127.0.0.1:2019 | `/etc/caddy/Caddyfile` |
| cloudflared | – | Tunnel per Token im systemd-Unit, Ingress-Regeln im Cloudflare-Dashboard |
| nas-storage (NxrthStack) | 3001, 3443 | Node/Express, `/opt/nas-storage-server`, „file storage server for NxrthStack Clip Gallery“, kein Git. **Am 3.12. auf Seyas Wunsch gestoppt und deaktiviert** (`sudo systemctl enable --now nas-storage` holt ihn zurück) |
| Docker: overseerr | 5055 | Config `/home/swbr/overseerr` |
| Docker: upsnap | 8090 | Daten `/home/swbr/upsnap/data` |
| wayvnc | 5900 | Remote-Desktop |
| cups | 631 lokal | Drucker |

### Caddy

Nur HTTP auf `.local`-Namen (mDNS): `plex.local`, `sonarr.local`, `radarr.local`, `prowlarr.local`, `transmission.local`, `nas.local` (→ nas-storage :3001). DriveReloaded kann hier als weiterer Block dazukommen.

### Samba

| Freigabe | Pfad | Rechte |
|---|---|---|
| `media` | `/mnt/media` | schreibend, nur Benutzer `swbr` |
| `Documents` | `/mnt/media/` (die **ganze** Platte) | schreibend, **guest ok**, `force user = swbr` |

**Risiko:** Die Freigabe `Documents` zeigt trotz ihres Namens auf die gesamte Platte und erlaubt Gastzugriff mit Schreibrechten. Jedes Gerät im Heimnetz kann ohne Passwort alle 5,4 TB löschen oder verschlüsseln. Am 3.12. behoben (siehe unten).

## Änderungen in Phase 0 (3.12.2026, mit `scripts/phase0-pi.sh`)

- smartd überwacht die Platte fest per `wwn-0x50014ee26c696802 -d sat`: Kurztest täglich 02:00, Langtest am 1. des Monats 03:00, Temperaturwarnung ab 45 °C. Sicherung: `/etc/smartd.conf.bak-20261203-1332`.
- Erster langer Selbsttest gestartet, Ende ca. 4.12. 02:15.
- Samba-Freigabe `Documents`: Gastzugriff aus (Anmeldung als `swbr` nötig). Sicherung: `/etc/samba/smb.conf.bak-20261203-1332`.
- Documents per robocopy nach `D:\DriveReloaded-Backup\Documents` am Home-PC kopiert (zweites Medium, noch nicht offsite).

Offen: Warnungen von smartd gehen noch an die lokale Mail von root und kommen nirgends an. Benachrichtigung per ntfy folgt.
