# Installer

`install.sh` richtet DriveReloaded auf einem Linux-Rechner ein (Debian 12, Ubuntu 24.04, Raspberry Pi OS; arm64 oder x86_64):

1. Rechner prüfen (root, systemd, Prozessor, Ports 80/443/8080 frei)
2. Pakete: `caddy`, `avahi-daemon`, `sqlite3`, `whiptail`
3. Speicherort wählen: dauerhaft eingebundene Platten (ext4, xfs, btrfs) oder eine **leere** Platte. Auf bestehenden Platten entsteht nur der Ordner `drivereloaded` (Dienstnutzer, 0700). Formatiert wird nur eine Platte ohne Partitionen und ohne jede Signatur, und nur nach Abtippen ihres Namens; sie wird per UUID in `/etc/fstab` unter `/srv/drivereloaded-platte` eingebunden.
4. Dienst aus `deploy/drivereloaded.service`, nur Datenpfad und `RequiresMountsFor` angepasst
5. HTTPS im Heimnetz unter `https://<rechnername>.local` über Caddy mit eigener Zertifizierungsstelle. Das Wurzelzertifikat liegt unter `http://<rechnername>.local/zertifikat`; jedes Gerät muss ihm einmal vertrauen, sonst gehen keine Passkeys.
6. Erster Admin-Link (24 h, einmal)

Nochmal ausführen ist sicher: Die Einstellungen stehen in `/etc/drivereloaded/install.conf`, vor dem Austausch der Programme wird `accounts.db` gesichert (die letzten 2 bleiben).

```
sudo bash install.sh --paket drivereloaded-<arch>.tar.gz
```

Das Paket enthält `drivereloaded-server`, `drivereloaded-mcp`, `web/` (gebaute Oberfläche) und `deploy/*.service`.

## Testen

`installer/test.sh <paket.tar.gz>` spielt Installation, zweiten Lauf und die Schutzregeln (fremder Ordner, Platte mit Dateisystem, falsche Bestätigung) in einem Wegwerf-Container mit systemd durch. Braucht Docker mit `--privileged`.

Nicht im Container prüfbar: das eigentliche Formatieren einer echten Platte (dort fehlt udev) und `.local` über mDNS von anderen Geräten.
