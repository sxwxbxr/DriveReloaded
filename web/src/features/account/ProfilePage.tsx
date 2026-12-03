import { Link } from 'react-router'
import { ACCESS_ROUTE } from '../../app/routes'
import { formatBytes, formatPercent } from '../../shared/lib/format'
import { Card, Facts } from '../../shared/ui/Card'
import { SessionsCard } from '../admin/SessionsCard'
import { useDriveOutlet } from '../drive/driveOutlet'
import { PasskeysCard } from './PasskeysCard'

/** Eigenes Konto: Belegung, Passkeys, eigene Sitzungen, Weg zu den Zugängen. */
export function ProfilePage() {
  const { account } = useDriveOutlet()
  // shortcut: Name und Bild fehlen, bis der Vertrag sie hat (Auth-Thread, api:-PR)
  return (
    <>
      <Card title="Profil" wide busy={account === null}>
        {account && (
          <Facts
            items={[
              ['Name', account.name],
              ['Rolle', account.isAdmin ? 'Admin' : 'Nutzer'],
              [
                'Belegt',
                account.quotaBytes === null
                  ? formatBytes(account.usedBytes)
                  : `${formatBytes(account.usedBytes)} von ${formatBytes(account.quotaBytes)} (${formatPercent(account.usedBytes, account.quotaBytes)})`,
              ],
              ['Grösste Datei', formatBytes(account.maxUploadBytes)],
              ['Zugänge', <Link key="access" to={ACCESS_ROUTE}>Für KI und Geräte verwalten</Link>],
            ]}
          />
        )}
      </Card>
      <PasskeysCard />
      {account && <SessionsCard user={account.name} />}
    </>
  )
}
