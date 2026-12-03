# DriveReloaded

Regeln für alle, die hier Code schreiben, stehen in CONTRIBUTING.md und gelten verbindlich:

@CONTRIBUTING.md

Arbeitsweise für jede Code-Aufgabe ist Ponytail (kleinste vollständige Änderung, nichts auf Vorrat, nie bei Prüfung, Fehlerbehandlung oder Sicherheit sparen):

@.claude/ponytail.md

Bei Widerspruch gilt CONTRIBUTING.md (z. B. Commits auf Deutsch, Zuständigkeiten). Antworten an Seya auf Deutsch, auch der Schluss mit „Nicht geprüft / Risiko“.
Vor jedem PR `/ponytail-review` über den eigenen Diff laufen lassen und Funde der Gruppe „Must fix“ beheben. `/ponytail-audit` prüft einen ganzen Bereich, `/ponytail-debt` listet alle `shortcut:`-Kommentare.

Zusätzlich für Claude:
- Vor jedem PR die drei Befehle aus „Lokal prüfen“ ausführen.
- Der API-Vertrag `docs/api/openapi.yaml` wird nur vom Server-Kern-Thread geändert.
- Nie Daten unter `/mnt/media` formatieren, verschieben oder löschen. DriveReloaded hat einen eigenen Unterordner.
- Änderungen an laufenden Diensten auf dem Pi nur nach ausdrücklicher Freigabe durch Seya.
