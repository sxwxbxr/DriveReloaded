# DriveReloaded

Eigene Google-Drive-Alternative auf einem Raspberry Pi 5, selbst gebaut (keine fertige Plattform wie Nextcloud), mit MCP-Schnittstelle für KI-Clients. Erreichbarkeit nach aussen über Cloudflare.

- Plan: Claude Doc „DriveReloaded: Umsetzungsplan“ (wird gerade an die Eigenentwicklung angepasst)
- Ist-Zustand des Pi: [docs/inventar-pi.md](docs/inventar-pi.md)
- Phase-0-Änderungen am Pi: [scripts/phase0-pi.sh](scripts/phase0-pi.sh)

## Server starten

```
cargo run -p drivereloaded-server
```

Umgebungsvariablen: `DR_DATA_DIR` (Standard `data`), `DR_BIND` (Standard `127.0.0.1:8080`). Endpunkte bisher: `GET /api/health`, `GET /api/files?path=<relativer Pfad>`.

Grundregel: Die Mediendaten unter `/mnt/media` werden nie formatiert oder verschoben. DriveReloaded bekommt einen eigenen Unterordner.

Keine Geheimnisse ins Repo (Tunnel-Token, Passwörter, `.env`).
