# Sicherung auf den Home-PC

Der Pi sichert `/mnt/media/drive` stündlich mit restic auf den Home-PC (`D:\DriveReloaded-Backup\restic`).
Ist der PC aus, wird der Lauf übersprungen; der nächste holt alles nach. Die Sicherung ist verschlüsselt und speichert nur Änderungen.

| Wo | Was |
|---|---|
| Pi | `/usr/local/sbin/drivereloaded-backup` (aus `deploy/drivereloaded-backup.sh`), `drivereloaded-backup.timer` (stündlich, root) |
| Pi | `/etc/drivereloaded/restic.env` und `restic.pass` (root, 0600, nie im Repo) |
| PC | `%LOCALAPPDATA%\Programs\DriveReloaded-Backup\`: `rest-server.exe`, `restic.exe`, die zwei Skripte aus `scripts/backup/` |
| PC | `%LOCALAPPDATA%\DriveReloaded-Backup\`: `.htpasswd`, `restic.pass`, Logs (nur für den eigenen Nutzer lesbar) |
| PC | Autostart `DriveReloaded-Backup.lnk` startet den Empfänger; Aufgabe „DriveReloaded-Backup aufräumen“ sonntags 12:00 |

- Der Empfänger hört nur auf der Tailscale-Adresse des PCs und arbeitet **append-only**: Der Pi kann Sicherungen anlegen, aber nicht löschen.
- Aufräumen (7 Tages-, 4 Wochen-, 6 Monatsstände) und `restic check` laufen deshalb auf dem PC.
- SQLite-Datenbanken werden vorher per `.backup` konsistent kopiert. Sie liegen im Snapshot unter `/var/lib/drivereloaded/backup-db/…`, mit denselben Pfaden wie unter `/mnt/media/drive`.
- Per `.backup` kopiert werden nur `meta/*.db` oben und je Ablage; Nutzerdateien (auch `.db`) landen unverändert in der Sicherung. Nicht gesichert werden laufende Uploads (`uploads/`), `meta/tmp` und die `accounts.db.bak-*` des Deploys.

**Das restic-Passwort ist der einzige Schlüssel.** Ohne es ist die Sicherung unlesbar. Bewahre es im Passwortmanager auf.

## Wiederherstellen (auf dem PC)

```powershell
$env:RESTIC_PASSWORD_FILE = "$env:LOCALAPPDATA\DriveReloaded-Backup\restic.pass"
$restic = "$env:LOCALAPPDATA\Programs\DriveReloaded-Backup\restic.exe"
& $restic -r D:\DriveReloaded-Backup\restic\drivereloaded snapshots
# ein Ordner aus dem neuesten Stand
& $restic -r D:\DriveReloaded-Backup\restic\drivereloaded restore 'latest:/mnt/media/drive/users/<id>/files/<Ordner>' --target C:\Wiederhergestellt
```

Für eine Vollwiederherstellung auf dem Pi den Dienst stoppen und `/mnt/media/drive` zurückspielen. Danach die Datenbanken aus `/var/lib/drivereloaded/backup-db/` an ihre Stelle legen (Besitzer `drivereloaded`, Ordner 0700).
