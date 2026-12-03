# drivereloaded-mcp

MCP-Server, über den KI-Clients (Claude, Gemini, …) die Dateien eines Nutzers lesen und durchsuchen.
Dünner Adapter über die REST-API (`docs/api/openapi.yaml`): Rechte, Papierkorb und Tresor-Sperre setzt
der Server durch. Dieser Crate blendet Tresor-Bereiche zusätzlich selbst aus.

## Werkzeuge

| Werkzeug | Endpunkt |
|---|---|
| `list_folder` | `GET /files` |
| `file_info` | `GET /files/meta` |
| `read_text_file` | `GET /files/content`, abschnittsweise bis 50 000 Zeichen |
| `search_files` | `GET /search` |
| `recent_files` | `GET /recent` |
| `list_versions` | `GET /versions` |
| `list_trash` | `GET /trash` |

Nur bei Scope `write`:

| Werkzeug | Endpunkt |
|---|---|
| `write_text_file` | `PUT /files`; ohne `if_match` nur Neuanlage, mit `if_match` Überschreiben (alte Fassung wird Version) |
| `create_folder` | `POST /folders` |
| `move_item` | `POST /files/move` |
| `move_to_trash` | `DELETE /files` (nie endgültig) |
| `restore_from_trash` | `POST /trash/{id}/restore` |

Endgültiges Löschen gibt es über MCP bewusst nicht. Bibliotheken (`@…`) und mit mir Geteiltes (`~…`) sind fremde Bereiche: lesbar, aber nie Ziel oder Quelle eines Schreibwerkzeugs.

## Einstellungen

| Variable | Standard | Zweck |
|---|---|---|
| `DR_API_URL` | `http://127.0.0.1:8080` | Server ohne `/api` |
| `DR_API_TOKEN` | – | API-Token mit `kind: mcp` aus `POST /api/tokens` |
| `DR_MCP_SCOPE` | `read` | `read` oder `write` |
| `DR_MCP_VAULT_FOLDERS` | `Tresor` | Ordner auf oberster Ebene, kommagetrennt, nie erreichbar |

## Ausprobieren auf dem Windows-PC

Solange es noch keine Anmeldung gibt, laufen Server und MCP-Server lokal, ohne Token.

1. Bauen (im Repo-Ordner, PowerShell):
   ```
   cargo build --release -p drivereloaded-server -p drivereloaded-mcp
   ```
2. Server mit einem Testordner starten und offen lassen:
   ```
   $env:DR_DATA_DIR="$HOME\DriveReloaded-Test"; .\target\release\drivereloaded-server.exe
   ```
3. In Claude Code eintragen (neues Terminal, im Repo-Ordner):
   ```
   claude mcp add drivereloaded --env DR_API_URL=http://127.0.0.1:8080 --env DR_MCP_SCOPE=write -- "$PWD\target\release\drivereloaded-mcp.exe"
   ```
   Für Claude Desktop stattdessen in `%APPDATA%\Claude\claude_desktop_config.json`:
   ```json
   {
     "mcpServers": {
       "drivereloaded": {
         "command": "F:\\Repositories\\DriveReloaded\\target\\release\\drivereloaded-mcp.exe",
         "env": { "DR_API_URL": "http://127.0.0.1:8080", "DR_MCP_SCOPE": "write" }
       }
     }
   }
   ```
   und Claude Desktop neu starten.
4. Claude bitten, z. B. „Leg in DriveReloaded einen Ordner Notizen mit einer Einkaufsliste an“
   oder „Was liegt in meinem Drive?“. Die Dateien erscheinen unter `DR_DATA_DIR\files`.

`DR_MCP_SCOPE` weglassen ergibt einen reinen Lesezugang. Suche und „zuletzt geändert“ melden
„noch nicht angeboten“, bis der Server sie hat.

## Später mit Anmeldung

Sobald der Server Tokens ausgibt (`POST /api/tokens` mit `kind: mcp`), kommt das Token als
`DR_API_TOKEN` dazu und `DR_API_URL` zeigt auf `https://drive.sweber.dev`.

Logs gehen nach stderr (`RUST_LOG=info`), stdout gehört dem Protokoll.
