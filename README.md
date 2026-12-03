# DriveReloaded

Self-hosted Google-Drive-Alternative auf einem Raspberry Pi 5: Nextcloud als Kern, darüber ein eigener MCP-Server für KI-Clients.

- Plan: siehe Claude Doc „DriveReloaded: Umsetzungsplan“
- Ist-Zustand des Pi: [docs/inventar-pi.md](docs/inventar-pi.md)

Grundregel: Die Mediendaten unter `/mnt/media` werden nie formatiert oder verschoben. Nextcloud bekommt einen eigenen Unterordner (`/mnt/media/drive`).

Keine Geheimnisse ins Repo (Tunnel-Token, App-Passwörter, `.env`).
