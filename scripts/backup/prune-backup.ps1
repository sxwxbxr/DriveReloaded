# Räumt die Sicherung auf dem Home-PC auf (der Pi darf das nicht: append-only). Wöchentlich per Aufgabenplanung.
# Behält 7 Tages-, 4 Wochen- und 6 Monatsstände und prüft danach das Repository.
$ErrorActionPreference = 'Stop'
$restic = Join-Path $env:LOCALAPPDATA 'Programs\DriveReloaded-Backup\restic.exe'
$conf = Join-Path $env:LOCALAPPDATA 'DriveReloaded-Backup'
$env:RESTIC_PASSWORD_FILE = Join-Path $conf 'restic.pass'
$repo = 'D:\DriveReloaded-Backup\restic\drivereloaded'
$log = Join-Path $conf 'prune.log'
"--- $(Get-Date -Format s)" | Add-Content $log
& $restic -r $repo forget --keep-daily 7 --keep-weekly 4 --keep-monthly 6 --prune *>> $log
& $restic -r $repo check *>> $log
if ($LASTEXITCODE -ne 0) { "check FEHLGESCHLAGEN ($LASTEXITCODE)" | Add-Content $log }
