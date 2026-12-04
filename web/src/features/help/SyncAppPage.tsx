import { Link } from 'react-router'
import type { ClientPlatform } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import { ACCESS_ROUTE } from '../../app/routes'
import { formatBytes } from '../../shared/lib/format'
import { useLoad } from '../../shared/lib/useLoad'
import buttonStyles from '../../shared/ui/Button.module.css'
import { Card } from '../../shared/ui/Card'
import macSettings from './einstellungen-mac.png'
import windowsSettings from './einstellungen-windows.png'
import styles from './SyncAppPage.module.css'
import trayMenu from './tray-menue.png'

/** Anleitung für Nicht-Techniker: Sync-App auf Windows oder Mac installieren und verbinden. */
export function SyncAppPage() {
  return (
    <Card title="DriveReloaded auf dem Computer" wide>
      <div className={styles.page}>
        <p>Die App hält einen Ordner auf deinem Computer mit deiner Ablage gleich. Was du dort ablegst, ist auch im Browser da, und umgekehrt.</p>

        <h3>1. Zugang für den Computer anlegen</h3>
        <ol>
          <li>
            Öffne <Link to={ACCESS_ROUTE}>Zugänge für KI und Geräte</Link> (auch oben rechts über dein Profil).
          </li>
          <li>
            Klicke auf <strong>Neuer Zugang</strong>, wähle <strong>Gerät (Sync)</strong> und <strong>Lesen und schreiben</strong>. Als Name eignet
            sich zum Beispiel „Laptop“.
          </li>
          <li>Lass das Fenster mit dem Token (eine lange Zeichenfolge) offen. Du brauchst es gleich.</li>
        </ol>

        <h3>2a. Windows</h3>
        <Download platform="windows-x86_64" label="App für Windows herunterladen" />
        <ol>
          <li>
            Öffne die Datei <code>DriveReloaded-Setup-….exe</code>. Zeigt Windows „Der Computer wurde durch Windows geschützt“, klicke auf{' '}
            <strong>Weitere Informationen</strong> und dann auf <strong>Trotzdem ausführen</strong>. Die Meldung kommt, weil die App nicht bei
            Microsoft registriert ist.
          </li>
          <li>Klicke dich durch die Installation und lass „DriveReloaded starten“ angehakt. Administratorrechte braucht es nicht.</li>
          <li>
            Das Fenster <strong>Einstellungen</strong> öffnet sich:
            <img className={styles.shot} src={windowsSettings} alt="Einstellungen der App unter Windows mit Server, Geräte-Token, Gerätename und Sync-Ordner" />
            <ul>
              <li>
                <strong>Server</strong> ist schon ausgefüllt.
              </li>
              <li>
                <strong>Geräte-Token:</strong> Kopiere das Token und füge es mit Strg+V ein.
              </li>
              <li>
                <strong>Gerätename:</strong> So erscheint der Computer später in deiner Liste.
              </li>
              <li>
                <strong>Sync-Ordner:</strong> Klicke auf <strong>Auswählen …</strong> und wähle einen leeren Ordner, zum Beispiel{' '}
                <code>DriveReloaded</code> in deinem Benutzerordner.
              </li>
              <li>
                <strong>Dateien bei Bedarf herunterladen:</strong> Angehakt lassen. Dann siehst du alle Dateien, sie werden aber erst beim Öffnen
                geladen und brauchen vorher keinen Platz.
              </li>
            </ul>
          </li>
          <li>
            Klicke auf <strong>Speichern</strong>.
          </li>
        </ol>

        <h3>2b. Mac</h3>
        <Download platform="macos-aarch64" label="App für Mac mit Apple-Chip (M1 und neuer)" />
        <Download platform="macos-x86_64" label="App für Mac mit Intel-Chip" />
        <p className={styles.muted}>Welchen Chip dein Mac hat, steht im Apple-Menü unter „Über diesen Mac“.</p>
        <ol>
          <li>
            Öffne die heruntergeladene Zip-Datei und ziehe <strong>DriveReloaded</strong> in den Ordner <strong>Programme</strong>.
          </li>
          <li>
            Öffne DriveReloaded aus dem Ordner Programme. Meldet der Mac, die App könne nicht geöffnet werden: Öffne{' '}
            <strong>Systemeinstellungen → Datenschutz &amp; Sicherheit</strong>, scrolle nach unten und klicke bei DriveReloaded auf{' '}
            <strong>Dennoch öffnen</strong>. Das kommt nur beim ersten Start, weil die App nicht bei Apple registriert ist.
          </li>
          <li>
            Das Fenster <strong>Einstellungen</strong> öffnet sich:
            <img className={styles.shot} src={macSettings} alt="Einstellungen der App auf dem Mac mit Server, Geräte-Token, Gerätename und Sync-Ordner" />
            <ul>
              <li>
                <strong>Server</strong> ist schon ausgefüllt.
              </li>
              <li>
                <strong>Geräte-Token:</strong> Kopiere das Token und füge es mit ⌘V ein.
              </li>
              <li>
                <strong>Sync-Ordner:</strong> Klicke auf <strong>Auswählen …</strong> und wähle einen leeren Ordner.
              </li>
              <li>
                <strong>Nur ausgewählte Ordner abgleichen:</strong> Wenn dein Mac wenig Platz hat, hake das an und wähle nur die Ordner, die du
                hier brauchst.
              </li>
            </ul>
          </li>
          <li>
            Klicke auf <strong>Speichern</strong>.
          </li>
        </ol>

        <h3>3. Im Alltag</h3>
        <p>
          Die App läuft unauffällig im Hintergrund. Ihr Symbol sitzt unter Windows unten rechts bei der Uhr (eventuell hinter dem kleinen Pfeil ^),
          auf dem Mac oben rechts in der Menüleiste. Ein Klick darauf zeigt das Menü:
        </p>
        <img className={styles.shot} src={trayMenu} alt="Menü der App mit Ordner öffnen, Web öffnen, Pause, Einstellungen und Beenden" />
        <ul>
          <li>
            <strong>Ordner öffnen:</strong> öffnet deinen Sync-Ordner.
          </li>
          <li>
            <strong>Pause:</strong> hält den Abgleich an, zum Beispiel unterwegs im Handy-Netz.
          </li>
          <li>
            <strong>Einstellungen:</strong> Token, Ordner oder Gerätename ändern.
          </li>
        </ul>
        <p>Updates installiert die App selbst.</p>

        <h3>Wenn etwas nicht klappt</h3>
        <ul>
          <li>
            <strong>„Server nicht erreichbar“ im Menü:</strong> Der Computer hat gerade kein Internet. Die App macht von selbst weiter, sobald es
            wieder da ist.
          </li>
          <li>
            <strong>„Geräte-Token ungültig“:</strong> Der Zugang wurde widerrufen. Lege in Schritt 1 einen neuen an und trage ihn unter
            Einstellungen ein.
          </li>
          <li>
            <strong>Computer verloren:</strong> Sperre seinen Zugang unter <Link to={ACCESS_ROUTE}>Zugänge für KI und Geräte</Link> mit{' '}
            <strong>Widerrufen</strong>.
          </li>
        </ul>
      </div>
    </Card>
  )
}

/** Knopf zum neuesten Release; solange keins auf dem Server liegt, ein Hinweis. */
function Download({ platform, label }: { platform: ClientPlatform; label: string }) {
  const api = useApi()
  const [release] = useLoad(() => api.latestClient(platform), platform)
  if (release.status === 'loading') return <p className={styles.download} aria-busy="true" />
  if (release.status === 'error') return <p className={`${styles.download} ${styles.muted}`}>{label}: gerade nicht abrufbar, bitte später erneut versuchen.</p>
  if (!release.data) return <p className={`${styles.download} ${styles.muted}`}>{label}: noch nicht verfügbar.</p>
  return (
    <p className={styles.download}>
      <a className={`${buttonStyles.button} ${buttonStyles.primary}`} href={release.data.url} download>
        {label}
      </a>{' '}
      <span className={styles.muted}>
        Version {release.data.version}, {formatBytes(release.data.size)}
      </span>
    </p>
  )
}
