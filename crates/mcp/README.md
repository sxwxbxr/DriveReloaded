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

## In einem KI-Client eintragen (stdio)

```json
{
  "mcpServers": {
    "drivereloaded": {
      "command": "drivereloaded-mcp",
      "env": { "DR_API_URL": "https://drive.sweber.dev", "DR_API_TOKEN": "<token>" }
    }
  }
}
```

Logs gehen nach stderr (`RUST_LOG=info`), stdout gehört dem Protokoll.
