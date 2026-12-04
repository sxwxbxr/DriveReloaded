# DriveReloaded

Eigene Google-Drive-Alternative auf einem Raspberry Pi 5, selbst gebaut (keine fertige Plattform wie Nextcloud), mit MCP-Schnittstelle für KI-Clients. Erreichbarkeit nach aussen über Cloudflare.

- Plan: Claude Doc „DriveReloaded: Umsetzungsplan“ (wird gerade an die Eigenentwicklung angepasst)
- Ist-Zustand des Pi: [docs/inventar-pi.md](docs/inventar-pi.md)
- Phase-0-Änderungen am Pi: [scripts/phase0-pi.sh](scripts/phase0-pi.sh)
- Mitarbeiten, Aufbau, Code-Regeln: [CONTRIBUTING.md](CONTRIBUTING.md)
- API-Vertrag für alle Clients: [docs/api/openapi.yaml](docs/api/openapi.yaml)

## Server starten

```
cargo run -p drivereloaded-server
```

Umgebungsvariablen: `DR_DATA_DIR` (Standard `data`), `DR_BIND` (Standard `127.0.0.1:8080`), `DR_WEB_DIR` (Standard `web/dist`, gebaute Weboberfläche, wird unter `/` ausgeliefert; Bau mit `VITE_API=http npm run build`), `DR_MAX_UPLOAD` (grösste Datei in Bytes, Standard 50 GB, gestreamt auf die Platte), `DR_ORIGIN` (öffentliche Adresse ohne `/` am Ende, Standard `http://localhost:8080`; daraus Passkey-Domain und Einladungslinks, z. B. `https://drive.sweber.dev`). Beim ersten Start ohne Konto schreibt der Server eine 24 h gültige Admin-Einladung ins Log. Passkeys und der Sitzungs-Cookie (Secure) gehen nur über HTTPS (oder localhost); zum Testen im Tailnet z. B. `tailscale serve` und `DR_ORIGIN=https://<pi>.<tailnet>.ts.net`. Mit `npm run dev` schickt der Browser `Origin: http://localhost:5173`, dann den Server mit `DR_ORIGIN=http://localhost:5173` starten.

Auf den Pi: `scripts/deploy-pi.sh <Ordner aus dem CI-Artefakt drivereloaded-aarch64>`, Dienste siehe `deploy/` (Server und MCP). Erreichbar per HTTPS nur im Tailnet über `tailscale serve` (`https://<pi>.<tailnet>.ts.net`, MCP unter `/mcp`); dafür müssen MagicDNS und HTTPS-Zertifikate im Tailnet aktiviert sein. SMART-Werte für die Verwaltung schreibt `deploy/drivereloaded-smart.timer` (root, stündlich) nach `/var/lib/drivereloaded/smart.json`; der Server liest sie über `DR_SMART_JSON`. Unter `DR_DATA_DIR` liegen `meta/accounts.db` (Konten, Sitzungen, Tokens) und je Nutzer `users/<id>/files/` (seine Dateien als normale Dateien) und `users/<id>/meta/` (Papierkorb, Versionen, SQLite). Jeder Nutzer sieht nur seine eigene Ablage.

Plattenzustand und SMART-Kurztest von der Admin-Seite: `deploy/drivereloaded-smart.{service,timer}` und `deploy/drivereloaded-smart-test.{path,service}` nach `/etc/systemd/system/` kopieren, dann `sudo systemctl enable --now drivereloaded-smart.timer drivereloaded-smart-test.path`. Der Server legt nur eine Anfrage-Datei unter `/run/drivereloaded/` ab, `smartctl` läuft als root ausserhalb des Servers.

Heute laufende Endpunkte (alle, auch die geplanten: [openapi.yaml](docs/api/openapi.yaml)):

| Endpunkt | Zweck |
|---|---|
| `GET /api/health` | Status, Version, Laufzeit |
| `GET /api/files?path=` | Ordnerinhalt |
| `PUT /api/files?path=&if_match=` | Datei anlegen (gestreamt, bis `DR_MAX_UPLOAD`); Ersetzen nur mit `if_match` (sonst 409), alte Fassung wird Version (bis 100 MB) |
| `POST/HEAD/PATCH/DELETE /api/uploads` | Upload in Stücken (tus 1.0.0), fortsetzbar, für Dateien über 100 MB über Cloudflare |
| `GET /api/files/meta?path=` | ein Eintrag mit id, rev, mime, blake3 |
| `GET /api/files/content?path=` | herunterladen, mit Range, ETag und `X-Content-Blake3` |
| `GET /api/files/zip?path=` | Ordner als ZIP, beim Senden erzeugt |
| `POST /api/folders` | Ordner anlegen `{path}` |
| `POST /api/files/move` | verschieben/umbenennen `{from, to, if_match}` |
| `DELETE /api/files?path=&if_match=` | in den Papierkorb, nie endgültig |
| `GET /api/trash` | Papierkorb |
| `POST /api/trash/{id}/restore` | wiederherstellen, belegter Name wird zu `Name (2)` |
| `GET /api/versions?path=` | frühere Fassungen einer Datei |
| `POST /api/versions/{id}/restore` | Version wieder aktuell machen, die jetzige wird Version |
| `PATCH /api/versions/{id}` | Version benennen (`label`) oder behalten (`keep`) |
| `GET/PUT/DELETE /api/favorites?path=` | Favoriten, wandern beim Verschieben mit |
| `PATCH /api/me` | eigenen Anzeigenamen setzen |
| `GET /api/search?q=&limit=` | Dateien nach Name suchen |
| `GET /api/recent?limit=` | zuletzt geänderte Dateien |
| `GET /api/search/content?q=` | Volltextsuche im Inhalt (PDF, Office, Text) mit Ausschnitt |
| `GET /api/files/text?path=` | Text einer Datei, live gelesen |
| `GET /api/client/latest?platform=` | neueste Sync-Client-Version (liest `client-releases/<platform>/latest.json`) |
| `GET /api/activity?before=&limit=` | eigene Änderungen (Aktivitätsprotokoll, 90 Tage) |
| `GET /api/admin/activity?user=` | Änderungen aller Nutzer (Admin) |

Alles ausser `/api/health` braucht eine Anmeldung. Öffentlich erst mit Passkey-Login.

Erstes Konto und Admin-Links: [docs/erstinbetriebnahme.md](docs/erstinbetriebnahme.md).

Grundregel: Die Mediendaten unter `/mnt/media` werden nie formatiert oder verschoben. DriveReloaded bekommt einen eigenen Unterordner.

Keine Geheimnisse ins Repo (Tunnel-Token, Passwörter, `.env`).
