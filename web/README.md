# Weboberfläche

React, Vite und TypeScript. Nutzerseite im Aufbau von Google Drive, später die Admin-Seite.
Regeln: [CONTRIBUTING.md](../CONTRIBUTING.md).

```
npm install
npm run dev      # http://localhost:5173, /api geht an den Server auf :8080
npm run check    # Typen, Lint, Tests (wie die CI)
npm run build    # nach dist/, der Server liefert das unter / aus
npm run e2e      # Ende-zu-Ende gegen den echten Server (vorher build und cargo build)
```

`npm run e2e` startet `../target/debug/drivereloaded-server` (anders: `DR_SERVER_BIN`) mit
leerer Ablage auf `localhost:8090`, nimmt die Admin-Einladung aus dem Log an und meldet sich
mit Chromiums virtuellem Authenticator per Passkey an. Tests liegen in `e2e/*.e2e.ts`.

## Aufbau

| Ort | Inhalt |
|---|---|
| `src/api/` | `DriveApi` (Schnittstelle zum Server), Datenmodell, Mock-Daten. `schema.gen.ts` ist aus `docs/api/openapi.yaml` generiert (`npm run api:types`), nie von Hand ändern. |
| `src/vault/` | Tresor im Browser. `wasm/` ist aus `crates/vault-wasm` generiert (`npm run wasm`, braucht Rust mit Ziel `wasm32-unknown-unknown` und `wasm-bindgen-cli` in derselben Version wie die Crate) und liegt im Repo, damit Build und Tests ohne Rust laufen. Nie von Hand ändern. |
| `src/app/` | Einstieg, Routen, Bereitstellung der API |
| `src/features/<bereich>/` | Eine Seite pro Ordner: Komponenten, Hooks, Styles, Tests nebeneinander |
| `src/shared/ui/` | Bausteine ohne Fachwissen: Menü, Dialog, Buttons, Icons |
| `src/shared/lib/` | Reine Funktionen: Formatierung, Pfade, Dateitypen |
| `src/styles/tokens.css` | Farben, Radien, Schatten. Farben nur hier definieren. |

Abhängigkeiten zeigen nach unten: `features` → `shared`, `api`; `shared` kennt keine Features.

## Daten

Standard ist der echte Server: `npm run dev` leitet `/api` an `127.0.0.1:8080` weiter,
`npm run build` erzeugt `dist/`, das der Server unter `/` ausliefert. Ohne Server:
`npm run dev:mock` mit Mock-Daten, die sich wie im Vertrag beschrieben verhalten
(Fehlercodes, `rev`, Papierkorb, Anmelden, Einladung `/einladung/demo`). Umgeschaltet wird
nur in `src/api/createApi.ts`. Bereiche, deren Endpunkt im Vertrag noch `planned` ist,
zeigen ihren Fehlerzustand, bis der Server sie liefert.
Fehler werden nach `error.code` ausgewertet, nie nach dem Text.

## Gestaltung

Vorlage ist der freigegebene Prototyp. Keine Erklärtexte, keine Verläufe, Linien-Icons statt Emoji,
Rechtsklick öffnet das Kontextmenü an der Mausposition, alles per Tastatur bedienbar.
