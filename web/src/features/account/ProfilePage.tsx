import { useState, type FormEvent } from 'react'
import { Link } from 'react-router'
import { useApi } from '../../app/ApiContext'
import { ACCESS_ROUTE } from '../../app/routes'
import { errorMessage } from '../../shared/lib/errorMessage'
import { formatBytes, formatPercent } from '../../shared/lib/format'
import { saveTheme, storedTheme, type Theme } from '../../shared/lib/theme'
import { Button } from '../../shared/ui/Button'
import { Card, Facts } from '../../shared/ui/Card'
import formStyles from '../../shared/ui/NameDialog.module.css'
import { SessionsCard } from '../admin/SessionsCard'
import { useDriveOutlet } from '../drive/driveOutlet'
import { PasskeysCard } from './PasskeysCard'
import styles from './ProfilePage.module.css'

/** Eigenes Konto: Belegung, Passkeys, eigene Sitzungen, Weg zu den Zugängen. */
export function ProfilePage() {
  const { account } = useDriveOutlet()
  return (
    <>
      <Card title="Profil" wide busy={account === null}>
        {account && (
          <Facts
            items={[
              ['Anzeigename', <DisplayNameField key="display" current={account.displayName ?? ''} />],
              ['Anmeldename', account.name],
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

/** Leer speichern entfernt den Anzeigenamen; danach lädt `/me` neu, damit auch die Kopfzeile ihn zeigt. */
function DisplayNameField({ current }: { current: string }) {
  const api = useApi()
  const { refresh } = useDriveOutlet()
  const [value, setValue] = useState(current)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string>()

  const save = async (event: FormEvent) => {
    event.preventDefault()
    setSaving(true)
    setError(undefined)
    try {
      setValue((await api.setDisplayName(value)).displayName ?? '')
      refresh()
    } catch (failure) {
      setError(errorMessage(failure, 'Speichern fehlgeschlagen'))
    } finally {
      setSaving(false)
    }
  }

  return (
    <form className={styles.inline} onSubmit={save}>
      <input
        aria-label="Anzeigename"
        className={formStyles.input}
        value={value}
        maxLength={60}
        placeholder="Wie der Anmeldename"
        aria-invalid={error ? true : undefined}
        onChange={(e) => setValue(e.target.value)}
      />
      {value.trim() !== current && (
        <Button type="submit" variant="primary" disabled={saving}>
          Speichern
        </Button>
      )}
      {error && (
        <p role="alert" className={formStyles.error}>
          {error}
        </p>
      )}
    </form>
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
