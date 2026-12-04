# drivereloaded-mcp

MCP-Server, über den KI-Clients (Claude, Gemini, …) die Dateien eines Nutzers lesen und durchsuchen.
Dünner Adapter über die REST-API (`docs/api/openapi.yaml`): Rechte, Papierkorb und Tresor-Sperre setzt
der Server durch. Dieser Crate blendet Tresor-Bereiche zusätzlich selbst aus.

## Werkzeuge

| Werkzeug | Endpunkt |
|---|---|
| `list_folder` | `GET /files` |
| `file_info` | `GET /files/meta` |
| `read_text_file` | Textdateien bis 8 MiB über `GET /files/content`, sonst (PDF, Word, Excel, PowerPoint, OpenDocument, grosse Dateien) `GET /files/text`; abschnittsweise bis 50 000 Zeichen |
| `search_files` | `GET /search` |
| `search_content` | `GET /search/content`, Volltext mit Ausschnitt, Tresor ausgefiltert |
| `recent_files` | `GET /recent` |
| `list_versions` | `GET /versions` |
| `list_trash` | `GET /trash` |

Nur bei Scope `write`:

| Werkzeug | Endpunkt |
|---|---|
| `write_text_file` | `PUT /files`; ohne `if_match` nur Neuanlage, mit `if_match` Überschreiben (alte Fassung wird Version) |
| `write_file` | wie `write_text_file`, Inhalt als Base64 für beliebige Dateien (PDF, Bilder, Office); im Fernzugriff bis etwa 48 MB je Aufruf |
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
| `DR_MCP_BIND` | – | Gesetzt (z. B. `127.0.0.1:8090`): Fernzugriff per HTTP unter `/mcp` statt stdio |
| `DR_ORIGIN` | – | Öffentliche Adresse, z. B. `https://drive.sweber.dev`; ihr Host wird zugelassen |

## Ausprobieren auf dem Windows-PC

Der Server verlangt eine Anmeldung. Der MCP-Server meldet sich mit einem API-Token (`kind: mcp`) an,
das man in einer angemeldeten Browser-Sitzung erzeugt.

1. Bauen (im Repo-Ordner, PowerShell):
   ```
   cargo build --release -p drivereloaded-server -p drivereloaded-mcp
   ```
2. Server mit einem Testordner starten und offen lassen:
   ```
   $env:DR_DATA_DIR="$HOME\DriveReloaded-Test"; .\target\release\drivereloaded-server.exe
   ```
   Beim ersten Start steht eine Admin-Einladung im Log. Sie im Browser öffnen und einen Passkey anlegen.
3. Token erzeugen: Im angemeldeten Browser-Tab unter `http://localhost:8080` die Entwicklerkonsole
   öffnen (F12) und ausführen:
   ```js
   fetch("/api/tokens", { method: "POST", headers: { "Content-Type": "application/json" },
     body: JSON.stringify({ name: "Claude", scope: "write", kind: "mcp" }) })
     .then(r => r.json()).then(t => console.log(t.secret))
   ```
   Das ausgegebene Geheimnis wird nur dieses eine Mal angezeigt. `scope: "read"` ergibt einen reinen Lesezugang.
4. In Claude Code eintragen (neues Terminal, im Repo-Ordner, `<token>` ersetzen):
   ```
   claude mcp add drivereloaded --env DR_API_URL=http://127.0.0.1:8080 --env DR_API_TOKEN=<token> --env DR_MCP_SCOPE=write -- "$PWD\target\release\drivereloaded-mcp.exe"
   ```
   Für Claude Desktop stattdessen in `%APPDATA%\Claude\claude_desktop_config.json`:
   ```json
   {
     "mcpServers": {
       "drivereloaded": {
         "command": "F:\\Repositories\\DriveReloaded\\target\\release\\drivereloaded-mcp.exe",
         "env": {
           "DR_API_URL": "http://127.0.0.1:8080",
           "DR_API_TOKEN": "<token>",
           "DR_MCP_SCOPE": "write"
         }
       }
     }
   }
   ```
   und Claude Desktop neu starten.
5. Claude bitten, z. B. „Leg in DriveReloaded einen Ordner Notizen mit einer Einkaufsliste an“
   oder „Was liegt in meinem Drive?“.

`DR_MCP_SCOPE=write` blendet nur die Schreibwerkzeuge ein; ob geschrieben werden darf, entscheidet
der Server anhand des Tokens. Ein Lese-Token wird beim Schreiben abgewiesen. Werkzeuge, deren
Endpunkt der Server noch nicht hat, melden „noch nicht angeboten“.

Gegen den Pi: `DR_API_URL=https://drive.sweber.dev` (bzw. die Tailnet-Adresse) und ein dort erzeugtes Token.

Logs gehen nach stderr (Standard `info`, sonst `RUST_LOG`), stdout gehört dem Protokoll.

## Fernzugriff (Streamable HTTP)

Mit `DR_MCP_BIND` läuft der Dienst ohne eigenes Token: jede Anfrage bringt `Authorization: Bearer <token>` mit, angenommen werden nur Tokens der Art `mcp`. Ohne gültiges Token antwortet er 401.

```
claude mcp add --transport http drivereloaded https://drive.sweber.dev/mcp --header "Authorization: Bearer <token>"
```

Für Connectoren in claude.ai braucht es OAuth. Ist `DR_ORIGIN` gesetzt, zeigt das 401 auf die Metadaten unter `/.well-known/oauth-protected-resource/mcp`. Sie verweisen auf den Autorisierungsserver im DriveReloaded-Server (`/.well-known/oauth-authorization-server`, `/oauth/*`); dort meldet man sich per Passkey an und stimmt zu.
