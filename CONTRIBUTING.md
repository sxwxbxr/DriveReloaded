# Mitarbeiten an DriveReloaded

Mehrere Entwickler (Menschen und Claude-Threads) arbeiten parallel. Diese Regeln halten den Code wartbar und die Bereiche unabhängig.

## Aufbau und Zuständigkeit

| Ort | Inhalt | Zuständig |
|---|---|---|
| `crates/protocol` | Typen auf der Leitung (Fehlerformat, Sync-Journal, später alle DTOs). Nur `serde`. | Server-Kern |
| `crates/core` | Fachlogik ohne HTTP: Ablage, Papierkorb, Versionen, SQLite | Server-Kern |
| `crates/server` | HTTP-API (axum), liefert später `web/dist` unter `/` aus | Server-Kern |
| `crates/mcp` | MCP-Server, dünner Adapter über die REST-API | MCP-Thread |
| `crates/sync-*` | Sync-Client (Windows, dann Mac) | Sync-Thread |
| `web/` | Weboberfläche (React, Vite, TypeScript) | Web-Thread |
| `installer/` | Server-Installer für andere Rechner (Shell) | Installer-Thread |
| `docs/api/openapi.yaml` | **Der Vertrag** zwischen Server und allen Clients | Server-Kern |

Abhängigkeiten zeigen nur nach innen: `server`, `mcp`, `sync-*` → `protocol`; nur `server` → `core`. Clients sprechen mit dem Server ausschliesslich über die API, nie direkt mit `core` oder der Datenbank.

Neue Crates unter `crates/` landen automatisch im Workspace (`members = ["crates/*"]`), die Wurzel-`Cargo.toml` muss dafür niemand anfassen.

## Der API-Vertrag

- Massgeblich ist `docs/api/openapi.yaml`. Jeder Endpunkt hat `x-status: implemented` oder `planned`. Gegen `planned` darf man bauen (Mocks), die Form gilt als zugesagt.
- Änderungen am Vertrag macht der Server-Kern in einem eigenen kleinen PR mit Präfix `api:`. Wünsche dafür an den Server-Kern-Thread, nicht selbst in der Datei ändern.
- Nur rückwärtskompatibel erweitern (neue Felder, neue Endpunkte). Bricht etwas, wird es vorher abgesprochen.
- Fehler sind immer `{"error":{"code":"…","message":"…"}}`. Clients entscheiden nach `code`, nie nach `message`.
- Adressiert wird per Pfad (`path`, relativ zur Ablage, `/` als Trenner, ohne führenden `/`). Jeder Eintrag trägt zusätzlich eine stabile `id` (bleibt bei Umbenennen und Verschieben gleich) und eine `rev` (ändert sich bei jeder Änderung, für `if_match`).

## Code-Regeln

Grundhaltung ist [Ponytail](.claude/ponytail.md): erst prüfen, ob etwas überhaupt nötig ist, dann Vorhandenes im Repo, dann Standardbibliothek, dann eine installierte Abhängigkeit, erst zuletzt neuer Code. Keine Abstraktion, Option oder Konfiguration, die niemand braucht. Nie gespart wird an Prüfung an der Vertrauensgrenze, Fehlerbehandlung gegen Datenverlust, Sicherheit und Barrierefreiheit.

- **Klein und benannt.** Funktionen tun eine Sache; Namen sagen was, Kommentare nur warum.
- **Fehler:** In Bibliotheken `Result` zurückgeben, kein `unwrap`/`expect` ausser in Tests und bei echten Invarianten (dann mit Begründung im `expect`). Fehler werden an genau einer Stelle in HTTP übersetzt (`ApiError` im Server). Interne Details (Pfade auf dem Pi) gehen nie in die Antwort, nur ins Log.
- **Vertrauensgrenze:** Alles von aussen (Pfade, Namen, Grössen) wird im Server geprüft, bevor es die Platte berührt. Pfade immer über `fs::resolve`.
- **Nie Daten verlieren:** Löschen geht in den Papierkorb, Überschreiben erzeugt eine Version, Schreiben läuft über Temp-Datei und Umbenennen.
- **Tests:** Jede neue Logik mit Verzweigung bekommt einen Test im selben PR. Ein Fehler wird zuerst mit einem Test nachgestellt, dann behoben.
- **Abhängigkeiten:** Nur wenn sie echte Arbeit sparen. Für ein paar Zeilen keine neue Crate.
- **Abkürzungen** mit bekannter Grenze markieren: `// shortcut: <Grenze>, <wann ausbauen>`.
- **Geheimnisse** (Tokens, Passwörter, `.env`) kommen nie ins Repo.

## Branches, Commits, PRs

- Branch-Präfix nach Bereich: `server/…`, `web/…`, `mcp/…`, `sync/…`, `docs/…`, `api/…`.
- Commit-Nachrichten auf Deutsch, Präfix nach Bereich: `server: Papierkorb wiederherstellen`.
- **Kleine PRs:** ein Thema, möglichst unter 400 geänderten Zeilen. Lieber zwei PRs nacheinander.
- Ein PR ist fertig, wenn die CI grün ist: `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, ARM-Build für den Pi. Für `web/` gilt der eigene Workflow `web.yml` (Lint, Typen, Tests), den der Web-Thread pflegt.
- Nur die eigenen Bereiche ändern. Wer etwas in einem fremden Bereich braucht, fragt den zuständigen Thread.

## Lokal prüfen

```
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
