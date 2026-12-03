# DriveReloaded

Regeln für alle, die hier Code schreiben, stehen in CONTRIBUTING.md und gelten verbindlich:

@CONTRIBUTING.md

Zusätzlich für Claude:
- Vor jedem PR die drei Befehle aus „Lokal prüfen“ ausführen.
- Der API-Vertrag `docs/api/openapi.yaml` wird nur vom Server-Kern-Thread geändert.
- Nie Daten unter `/mnt/media` formatieren, verschieben oder löschen. DriveReloaded hat einen eigenen Unterordner.
- Änderungen an laufenden Diensten auf dem Pi nur nach ausdrücklicher Freigabe durch Seya.
