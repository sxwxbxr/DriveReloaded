# Dateien bei Bedarf unter macOS (File Provider)

Stand: geplant, nicht gebaut. Unter Windows gibt es die Funktion schon (`crates/sync-cfapi`, Schalter in den Einstellungen).

## Warum noch nicht gebaut

macOS lädt Platzhalter nur über eine **File-Provider-Erweiterung** (`NSFileProviderReplicatedExtension`). Das ist ein eigenes Bundle in der App unter `Contents/PlugIns`, das macOS getrennt startet. Signieren lässt es sich nur mit einem Provisioning-Profil mit App-Group, und das gibt es nur mit einem kostenpflichtigen Apple-Entwicklerkonto. Die ad-hoc-Signatur aus `sync-app.yml` genügt nicht.

## Was schon passt

- Der Kern ist plattformunabhängig: `Placeholders` (#88) legt Platzhalter an, `scan::is_online_only` erkennt am Mac `SF_DATALESS` (#87). Der Abgleich liest nur online liegende Dateien nie.
- Jede Kennung im Platzhalter trägt die erwartete Prüfsumme und den Server-Pfad (`sync-cfapi`). Dasselbe Format passt als `NSFileProviderItemIdentifier` bzw. als Versionsangabe.

## Plan, sobald ein Konto da ist

1. Die Erweiterung in Swift, so dünn wie möglich, mit `fetchContents` (Inhalt vom Server holen und prüfen), `item(for:)` und `enumerator` aus einem gemeinsamen Zustand. Die Logik bleibt in Rust: Die Erweiterung ruft eine kleine C-Schnittstelle einer Rust-Bibliothek auf (`crates/sync-fileprovider`, `staticlib`), die `HttpRemote` und die Prüfsummenprüfung wiederverwendet.
2. Die App meldet die Domain mit `NSFileProviderManager.add(domain)` an. Damit wandert der Sync-Ordner nach `~/Library/CloudStorage/DriveReloaded-…` (Vorgabe von macOS). Das Token teilen App und Erweiterung über die App-Group im Schlüsselbund.
3. Gebaut, signiert und notarisiert wird in `sync-app.yml` mit Developer ID. Das Zertifikat liegt nur in den GitHub-Secrets.

Bis dahin gleicht der Mac voll ab. Der Schalter in den Einstellungen ist dort ausgeblendet (#95).
