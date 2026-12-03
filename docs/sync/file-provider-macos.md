# Dateien bei Bedarf unter macOS (File Provider)

Stand: geplant, nicht gebaut. Unter Windows gibt es die Funktion schon (`crates/sync-cfapi`, Schalter in den Einstellungen).

## Warum noch nicht gebaut

macOS lädt Platzhalter nur über eine **File-Provider-Erweiterung** (`NSFileProviderReplicatedExtension`). Das ist ein eigenes Bundle in der App unter `Contents/PlugIns`, das macOS getrennt startet. Signieren lässt es sich nur mit einem Provisioning-Profil mit App-Group, und das gibt es nur mit einem kostenpflichtigen Apple-Entwicklerkonto. Die ad-hoc-Signatur aus `sync-app.yml` genügt nicht.

## Was schon passt

- Der Kern ist plattformunabhängig: `Placeholders` (#88) legt Platzhalter an, `scan::is_online_only` erkennt am Mac `SF_DATALESS` (#87). Der Abgleich liest Dateien, die nur online liegen, nie.
- Die Prüfsummenprüfung beim Abruf aus `sync-cfapi` (erst vollständig laden, dann prüfen, dann übergeben) lässt sich übernehmen.

## Plan, sobald ein Konto da ist

1. Die Erweiterung in Swift, so dünn wie möglich. Die Logik bleibt in Rust: Die Erweiterung ruft eine kleine C-Schnittstelle einer Rust-Bibliothek auf (`crates/sync-fileprovider`, `staticlib`), die `HttpRemote` und die Prüfsummenprüfung wiederverwendet.
   - Im Replicated-Modell gleicht die Erweiterung selbst in beide Richtungen ab. Lokale Änderungen meldet macOS über `createItem`/`modifyItem`/`deleteItem`, Server-Änderungen holt `enumerateChanges` aus dem Sync-Journal. Der Ordner-Abgleich (`SyncEngine` mit Scan) läuft unter `~/Library/CloudStorage/…` **nicht** zusätzlich, sonst arbeiten zwei Abgleiche gegeneinander. Wiederverwendet werden nur Remote, Prüfsumme und Konfliktbenennung.
   - `NSFileProviderItemIdentifier` ist die stabile Eintrags-`id` des Servers. Sie bleibt bei Bearbeiten, Umbenennen und Verschieben gleich. `itemVersion` ist `rev` (Inhalt) bzw. die Prüfsumme. Dafür muss `RemoteFile` die `id` aus dem Journal mitführen. Die Kennung `hash\npath` aus `sync-cfapi` ist dafür nicht stabil genug.
2. Die App meldet die Domain mit `NSFileProviderManager.add(domain)` an. Damit wandert der Sync-Ordner nach `~/Library/CloudStorage/DriveReloaded-…` (Vorgabe von macOS). Das Token teilen App und Erweiterung über die App-Group im Schlüsselbund.
3. Gebaut, signiert und notarisiert wird in `sync-app.yml` mit Developer ID. Das Zertifikat liegt nur in den GitHub-Secrets. Wegen der macOS-Runner gilt die Regel „Mac/Win nur auf main oder per Label `mac-win`“.

Bis dahin gleicht der Mac voll ab. Der Schalter in den Einstellungen ist dort ausgeblendet (#95).
