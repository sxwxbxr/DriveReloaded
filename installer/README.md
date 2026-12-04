# Installer

`install.sh` richtet DriveReloaded auf einem Linux-Rechner ein (Debian 12, Ubuntu 24.04, Raspberry Pi OS; arm64 oder x86_64):

1. Rechner prüfen (root, systemd, Prozessor, Ports 80/443/8080 frei)
2. Pakete: `caddy`, `avahi-daemon`, `sqlite3`, `whiptail`
3. Speicherort wählen: dauerhaft eingebundene Platten (ext4, xfs, btrfs) oder eine **leere** Platte. Auf bestehenden Platten entsteht nur der Ordner `drivereloaded` (Dienstnutzer, 0700). Formatiert wird nur eine Platte ohne Partitionen und ohne jede Signatur, und nur nach Abtippen ihres Namens; sie wird per UUID in `/etc/fstab` unter `/srv/drivereloaded-platte` eingebunden.
4. Dienst aus `deploy/drivereloaded.service`, nur Datenpfad und `RequiresMountsFor` angepasst
5. HTTPS im Heimnetz unter `https://<rechnername>.local` über Caddy mit eigener Zertifizierungsstelle. Das Wurzelzertifikat liegt unter `http://<rechnername>.local/zertifikat`; jedes Gerät muss ihm einmal vertrauen, sonst gehen keine Passkeys.
6. Extras, einzeln abwählbar: KI-Zugang (MCP, `drivereloaded-mcp` unter `/mcp`) und Plattenüberwachung (SMART, nur wenn `smartctl` die Platte unter dem Datenordner lesen kann). Ohne Menü steuern `DR_MCP=0` und `DR_SMART=0`.
7. Sicherung (wählbar): stündlich per restic (`deploy/drivereloaded-backup.sh`) in einen Ordner auf einer **anderen** Platte oder an einen rest-server (`rest:http://…`). Ohne Menü `DR_BACKUP=<ordner|rest:…>`. Der Schlüssel wird einmal angezeigt und steht in `/etc/drivereloaded/restic.env` (0600), die bei `--entfernen` bleibt. Ein Ordner wird nur bei der Ersteinrichtung angelegt; fehlt die Platte später, schlägt der Lauf fehl statt auf die Systemplatte zu schreiben.
8. Erster Admin-Link (24 h, einmal)

Nochmal ausführen ist sicher: Die Einstellungen stehen in `/etc/drivereloaded/install.conf`, vor dem Austausch der Programme wird `accounts.db` gesichert (die letzten 2 bleiben).

```
curl -fsSLO https://github.com/sxwxbxr/DriveReloaded/releases/latest/download/install.sh
sudo bash install.sh                      # Installation und Update (lädt das neueste Paket)
sudo bash /opt/drivereloaded/install.sh --entfernen              # Daten bleiben
sudo bash install.sh --daten-loeschen <datenordner>              # nur nach --entfernen, mit Abtippen
sudo bash /opt/drivereloaded/check.sh https://drive.example.org  # Zugang von aussen prüfen
```

Startet nach einem Update die neue Version nicht, setzt `install.sh` die alte wieder ein (die Datenbanken bleiben, wie die neue sie hinterlassen hat).

## Pakete

`installer/paket.sh <programme> <web/dist> <ziel.tar.gz>` packt `drivereloaded-server`, `drivereloaded-mcp`, `check.sh`, `web/` und die Units aus `deploy/`, dazu eine `.sha256`. `.github/workflows/release.yml` baut das bei jedem Tag `v*` für x86_64 und aarch64 und hängt es mit `install.sh` an das GitHub-Release. Ein eigenes Paket installiert `install.sh --paket <datei>`.

`anleitung.html` ist die Anleitung für Nicht-Techniker (Pi, PC, Zertifikat je Gerät, Cloudflare-Tunnel).

## Testen

`installer/test.sh <paket.tar.gz>` spielt Installation, zweiten Lauf und die Schutzregeln (fremder Ordner, Platte mit Dateisystem, falsche Bestätigung) in einem Wegwerf-Container mit systemd durch. Braucht Docker mit `--privileged`.

Nicht im Container prüfbar: das eigentliche Formatieren einer echten Platte (dort fehlt udev) und `.local` über mDNS von anderen Geräten.
