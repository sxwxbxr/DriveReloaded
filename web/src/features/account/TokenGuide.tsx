import { Link } from 'react-router'
import type { TokenKind } from '../../api/types'
import { SYNC_APP_ROUTE } from '../../app/routes'
import styles from './AccessPage.module.css'
import { isPrivateHost } from './privateHost'

/** Aufklappbare Hilfe im Dialog „Neuer Zugang“: wofür die Arten und Rechte da sind. */
export function TokenHelp() {
  return (
    <details className={styles.help}>
      <summary>Was wähle ich?</summary>
      <dl>
        <dt>Gerät (Sync)</dt>
        <dd>
          Für die DriveReloaded-App auf Windows oder Mac. Sie hält einen Ordner auf dem Computer mit deiner Ablage gleich.{' '}
          <Link to={SYNC_APP_ROUTE}>Download und Anleitung</Link>
        </dd>
        <dt>KI (MCP)</dt>
        <dd>
          Für KI-Programme wie Claude Code, die deine Dateien lesen oder ablegen sollen. Den Tresor sehen sie nie. Für Claude oder ChatGPT als
          Konnektor brauchst du keinen Zugang, siehe „In Claude oder ChatGPT verbinden“ auf dieser Seite.
        </dd>
        <dt>Nur lesen</dt>
        <dd>Kann Dateien ansehen und herunterladen, aber nichts ändern.</dd>
        <dt>Lesen und schreiben</dt>
        <dd>Kann auch hochladen, umbenennen und löschen. Gelöschtes landet im Papierkorb.</dd>
      </dl>
      <p>Der Name hilft dir nur, den Zugang später wiederzuerkennen, z. B. „Laptop“ oder „Claude Code“.</p>
    </details>
  )
}

/** Schritte nach dem Anlegen: wohin das Token gehört. `origin` ist die Adresse dieses Servers. */
export function SetupSteps({ kind, secret, origin }: { kind: TokenKind; secret: string; origin: string }) {
  return (
    <ol className={styles.steps}>
      {kind === 'device' ? (
        <>
          <li>Öffne auf dem Computer die DriveReloaded-App und dort die Einstellungen.</li>
          <li>
            Trage als Server-Adresse <code className={styles.code}>{origin}</code> ein.
          </li>
          <li>Füge das Token ein (Kopieren, dann Strg+V bzw. ⌘V) und speichere.</li>
        </>
      ) : (
        <>
          <li>Öffne ein Terminal auf dem Computer, auf dem Claude Code läuft.</li>
          <li>
            Füge diesen Befehl ein und starte ihn:
            <code className={styles.code}>{`claude mcp add --transport http drivereloaded ${origin}/mcp --header "Authorization: Bearer ${secret}"`}</code>
          </li>
          <li>Andere Programme brauchen die Adresse {`${origin}/mcp`} und das Token als „Bearer“-Token.</li>
        </>
      )}
      <li>Geht das Gerät verloren oder brauchst du den Zugang nicht mehr: hier unter „Widerrufen“ sperren.</li>
    </ol>
  )
}

/** Anleitung: DriveReloaded als Konnektor in Claude (Web, Desktop, App) und ChatGPT hinterlegen. */
export function ConnectorGuide({ origin }: { origin: string }) {
  const url = `${origin}/mcp`
  // shortcut: Menünamen von Claude und ChatGPT Stand Dezember 2026, bei Änderungen der Dienste nachziehen
  return (
    <details className={styles.help}>
      <summary>In Claude oder ChatGPT verbinden</summary>
      {isPrivateHost(new URL(origin).hostname) && (
        <p role="note" className={styles.notice}>
          Geht noch nicht: Claude und ChatGPT verbinden sich aus ihrer Cloud, DriveReloaded ist aber nur in deinem eigenen Netz erreichbar. Das
          klappt, sobald es öffentlich erreichbar ist. Bis dahin: Claude Code mit einem Zugang „KI (MCP)“ verbinden („Neuer Zugang“).
        </p>
      )}
      <h3 className={styles.guideTitle}>Claude (Browser, Desktop-App und Handy)</h3>
      <ol className={styles.steps}>
        <li>
          Auf claude.ai unter Anpassen → Konnektoren (
          <a href="https://claude.ai/customize/connectors" target="_blank" rel="noreferrer">
            direkt öffnen
          </a>
          ) „Hinzufügen“ und dann „Benutzerdefinierten Konnektor hinzufügen“ wählen.
        </li>
        <li>
          Name „DriveReloaded“, als URL <code className={styles.code}>{url}</code> eintragen und weiter.
        </li>
        <li>Die Anmeldung so lassen wie vorgeschlagen (OAuth) und „Hinzufügen“. Danach mit deinem Passkey anmelden und zustimmen.</li>
        <li>Im Chat über „+“ → Konnektoren DriveReloaded einschalten. Das gilt dann auch in der Desktop-App und auf dem Handy.</li>
      </ol>
      <h3 className={styles.guideTitle}>ChatGPT (nur im Browser, Plus, Pro oder Business)</h3>
      <ol className={styles.steps}>
        <li>Auf chatgpt.com unter Einstellungen → Apps → Erweitert den Entwicklermodus einschalten.</li>
        <li>
          „App erstellen“, Name „DriveReloaded“, als URL <code className={styles.code}>{url}</code> und als Anmeldung OAuth wählen, speichern.
          Danach mit deinem Passkey anmelden und zustimmen.
        </li>
        <li>Im Chat über „+“ → Entwicklermodus DriveReloaded auswählen.</li>
      </ol>
      <p>Heisst ein Menü anders, in den Einstellungen nach „Konnektor“ bzw. „Entwicklermodus“ suchen. Trennen kannst du jederzeit hier oben mit „Widerrufen“.</p>
    </details>
  )
}
