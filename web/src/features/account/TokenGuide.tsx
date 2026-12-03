import type { TokenKind } from '../../api/types'
import styles from './AccessPage.module.css'

/** Aufklappbare Hilfe im Dialog „Neuer Zugang“: wofür die Arten und Rechte da sind. */
export function TokenHelp() {
  return (
    <details className={styles.help}>
      <summary>Was wähle ich?</summary>
      <dl>
        <dt>Gerät (Sync)</dt>
        <dd>Für die DriveReloaded-App auf Windows oder Mac. Sie hält einen Ordner auf dem Computer mit deiner Ablage gleich.</dd>
        <dt>KI (MCP)</dt>
        <dd>
          Für KI-Programme wie Claude Code oder Claude Desktop, die deine Dateien lesen oder ablegen sollen. Den Tresor sehen sie nie. Für
          claude.ai im Browser brauchst du keinen Zugang: Dort meldest du dich beim Verbinden mit deinem Passkey an.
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
