# Empfänger für die restic-Sicherung des Pi, auf dem Home-PC. Startet bei der Anmeldung (Autostart-Verknüpfung).
# Hört nur auf der Tailscale-Adresse, nimmt nur an (append-only): ein gekaperter Pi kann keine Sicherung löschen.
# Aufräumen macht prune-backup.ps1 hier auf dem PC, direkt auf dem Ordner.
$ErrorActionPreference = 'Stop'
$bin = Join-Path $env:LOCALAPPDATA 'Programs\DriveReloaded-Backup\rest-server.exe'
$conf = Join-Path $env:LOCALAPPDATA 'DriveReloaded-Backup'
$data = 'D:\DriveReloaded-Backup\restic'
$tailscale = 'C:\Program Files\Tailscale\tailscale.exe'
while ($true) {
    $ip = (& $tailscale ip -4 2>$null | Select-Object -First 1)
    if ($ip) {
        & $bin --path $data --listen "${ip}:8000" --append-only --htpasswd-file (Join-Path $conf '.htpasswd') `
            --log (Join-Path $conf 'rest-server.log')
    }
    # Tailscale noch nicht verbunden oder Absturz: in einer Minute neu versuchen
    Start-Sleep -Seconds 60
}
