# Weboberfläche

React, Vite und TypeScript. Nutzerseite im Aufbau von Google Drive, später die Admin-Seite.
Regeln: [CONTRIBUTING.md](../CONTRIBUTING.md).

```
npm install
npm run dev      # http://localhost:5173, /api geht an den Server auf :8080
npm run check    # Typen, Lint, Tests (wie die CI)
npm run build    # nach dist/, der Server liefert das unter / aus
```

## Aufbau

| Ort | Inhalt |
|---|---|
| `src/api/` | `DriveApi` (Schnittstelle zum Server), Datenmodell, Mock-Daten. `schema.gen.ts` ist aus `docs/api/openapi.yaml` generiert (`npm run api:types`), nie von Hand ändern. |
| `src/app/` | Einstieg, Routen, Bereitstellung der API |
| `src/features/<bereich>/` | Eine Seite pro Ordner: Komponenten, Hooks, Styles, Tests nebeneinander |
| `src/shared/ui/` | Bausteine ohne Fachwissen: Menü, Dialog, Buttons, Icons |
| `src/shared/lib/` | Reine Funktionen: Formatierung, Pfade, Dateitypen |
| `src/styles/tokens.css` | Farben, Radien, Schatten. Farben nur hier definieren. |

Abhängigkeiten zeigen nach unten: `features` → `shared`, `api`; `shared` kennt keine Features.

## Daten

Ohne Angabe läuft alles gegen `MockDriveApi` und `MockAdminApi`, die sich wie im Vertrag
beschrieben verhalten (Fehlercodes, `rev`, Papierkorb). Gegen den echten Server:
`VITE_API=http npm run dev` bzw. `VITE_API=http npm run build`. Umgeschaltet wird nur in
`src/api/createApi.ts`. Bereiche, deren Endpunkt im Vertrag noch `planned` ist, zeigen im
HTTP-Modus ihren Fehlerzustand, bis der Server sie liefert.
Fehler werden nach `error.code` ausgewertet, nie nach dem Text.

## Gestaltung

Vorlage ist der freigegebene Prototyp. Keine Erklärtexte, keine Verläufe, Linien-Icons statt Emoji,
Rechtsklick öffnet das Kontextmenü an der Mausposition, alles per Tastatur bedienbar.
