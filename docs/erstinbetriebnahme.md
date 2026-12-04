# Erstinbetriebnahme: erstes Admin-Konto

Konten entstehen nur über Einladungslinks; ein Passwort gibt es nicht. Den ersten Link erzeugt der Server selbst, und nur wer auf dem Pi angemeldet ist, sieht ihn.

## Ablauf nach dem ersten Deploy

1. Deploy wie im README (`scripts/deploy-pi.sh …`). Das Skript setzt `DR_ORIGIN=https://<pi>.<tailnet>.ts.net` in `/etc/drivereloaded.env`. Passkeys funktionieren nur unter genau dieser Adresse und nur über HTTPS. Auf dem Pi muss `sqlite3` installiert sein (`sudo apt install sqlite3`), weil das Skript vor jedem Deploy die Kontodatenbank sichert.
2. Link holen, auf dem Pi:
   ```
   journalctl -u drivereloaded | grep -o 'https://.*/einladung/[A-Za-z0-9_-]*' | tail -1
   ```
   Der Server schreibt beim Start einen Link ins Log, solange es noch kein Konto und keine offene Admin-Einladung gibt. Ein Neustart erzeugt also keinen weiteren, der letzte Link im Journal gilt. Ist das Journal flüchtig (kein `/var/log/journal`), fehlt der Link nach einem Reboot, und ein Neustart erzeugt keinen neuen; dann den Befehl `admin-einladung` weiter unten verwenden.
3. Den Link auf dem Gerät öffnen, das den Passkey speichern soll (Handy, Mac), Namen wählen, Passkey anlegen. Danach bist du angemeldet und Admin.
4. Weitere Geräte und Personen lädst du in der Verwaltung unter „Einladungen“ ein.

Der Link gilt 24 h und nur einmal. Abgelaufen? Dann erzeugt `sudo systemctl restart drivereloaded` einen neuen, solange noch kein Konto existiert.

## Neuer Admin-Link später (z. B. Passkey verloren)

Auf dem Pi, als Dienstnutzer und mit derselben Umgebung wie der Dienst:

```
sudo systemd-run --pipe --wait --quiet -p User=drivereloaded -p EnvironmentFile=/etc/drivereloaded.env \
  -E DR_DATA_DIR=/mnt/media/drive /opt/drivereloaded/drivereloaded-server admin-einladung
```

Das legt eine neue Admin-Einladung an (24 h, einmal) und gibt den Link aus; der laufende Dienst muss dafür nicht gestoppt werden. Mit dem Link entsteht ein **neues** Admin-Konto; das alte bleibt bestehen.

## Neue Adresse (z. B. Umzug auf drive.sweber.dev)

Passkeys gelten nur für die Adresse, unter der sie angelegt wurden. Nach dem Wechsel von `DR_ORIGIN` in `/etc/drivereloaded.env` und `sudo systemctl restart drivereloaded` braucht jedes Konto einen neuen Passkey für die neue Adresse:

```
sudo systemd-run --pipe --wait --quiet -p User=drivereloaded -p EnvironmentFile=/etc/drivereloaded.env \
  -E DR_DATA_DIR=/mnt/media/drive /opt/drivereloaded/drivereloaded-server passkey-einladung seya
```

Den Link unter der neuen Adresse öffnen und den Passkey anlegen. Er kommt zum **bestehenden** Konto, Dateien und Rechte bleiben. Für weitere Nutzer denselben Befehl mit deren Nutzernamen verwenden. Die alten Passkeys bleiben in der Liste und lassen sich im Profil entfernen.

## Sicherheit

- Der Link steht im Journal des Pi. Wer dort lesen darf (sudo, Gruppen `adm`/`systemd-journal`), könnte ihn einlösen, solange er offen ist. Nach dem Einlösen ist er wertlos.
- In der Datenbank liegt nur ein SHA-256 des Links, nie der Link selbst.
- Offene Einladungen siehst und widerrufst du in der Verwaltung.
