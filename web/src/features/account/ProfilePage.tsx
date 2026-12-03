import { useState } from 'react'
import { Link } from 'react-router'
import { ACCESS_ROUTE } from '../../app/routes'
import { formatBytes, formatPercent } from '../../shared/lib/format'
import { saveTheme, storedTheme, type Theme } from '../../shared/lib/theme'
import { Card, Facts } from '../../shared/ui/Card'
import formStyles from '../../shared/ui/NameDialog.module.css'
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
              ['Max. Grösse pro Upload', formatBytes(account.maxUploadBytes)],
              ['Zugänge', <Link key="access" to={ACCESS_ROUTE}>Für KI und Geräte verwalten</Link>],
              ['Darstellung', <ThemeSelect key="theme" />],
            ]}
          />
        )}
      </Card>
      <PasskeysCard />
      {account && <SessionsCard user={account.name} />}
    </>
  )
}

const THEMES: Record<Theme, string> = { system: 'Wie System', light: 'Hell', dark: 'Dunkel' }

function ThemeSelect() {
  const [theme, setTheme] = useState(storedTheme)
  const choose = (next: Theme) => {
    saveTheme(next)
    setTheme(next)
  }
  return (
    <select aria-label="Darstellung" className={formStyles.input} value={theme} onChange={(e) => choose(e.target.value as Theme)}>
      {Object.entries(THEMES).map(([value, label]) => (
        <option key={value} value={value}>
          {label}
        </option>
      ))}
    </select>
  )
}
