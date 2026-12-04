import { useEffect, useState } from 'react'
import { Link, useNavigate, useSearchParams } from 'react-router'
import type { Account } from '../../api/types'
import { ACCESS_ROUTE, ACTIVITY_ROUTE, ADMIN_ROUTE, MY_SHARES_ROUTE, PROFILE_ROUTE, SYNC_APP_ROUTE } from '../../app/routes'
import { Icon } from '../../shared/ui/Icon'
import { Menu } from '../../shared/ui/Menu'
import type { Point } from '../../shared/ui/menuPosition'
import { belowElement } from './entryEvents'
import { Logo } from '../../app/layout/Logo'
import styles from './Header.module.css'

export const SEARCH_PARAM = 'q'
/** Erst nach einer Tipp-Pause suchen, damit nicht jeder Buchstabe eine Anfrage an den Pi auslöst. */
export const SEARCH_DELAY_MS = 300

export function Header({ account, onLogout }: { account: Account | null; onLogout: () => void }) {
  const [accountMenu, setAccountMenu] = useState<Point | null>(null)
  const navigate = useNavigate()
  const [params, setParams] = useSearchParams()
  const query = params.get(SEARCH_PARAM) ?? ''
  const [text, setText] = useState(query)
  const [shownQuery, setShownQuery] = useState(query)

  // Ändert sich die Adresse von aussen (Navigation, Zurück), folgt das Feld.
  if (shownQuery !== query) {
    setShownQuery(query)
    setText(query)
  }

  useEffect(() => {
    if (text === query) return
    const timer = setTimeout(() => {
      const next = new URLSearchParams(params)
      if (text) next.set(SEARCH_PARAM, text)
      else next.delete(SEARCH_PARAM)
      setParams(next, { replace: true })
    }, SEARCH_DELAY_MS)
    return () => clearTimeout(timer)
  }, [text, query, params, setParams])

  return (
    <header className={styles.header}>
      <Logo />
      <label className={styles.search}>
        <Icon name="search" />
        <input
          type="search"
          aria-label="In Drive suchen"
          placeholder="In Drive suchen"
          value={text}
          onChange={(event) => setText(event.target.value)}
        />
      </label>
      <div className={styles.end}>
        {account?.isAdmin && (
          <Link to={ADMIN_ROUTE} aria-label="Verwaltung" title="Verwaltung" className={styles.iconLink}>
            <Icon name="settings" />
          </Link>
        )}
        {account && (
          <button
            type="button"
            className={styles.avatar}
            title={account.displayName ?? account.name}
            aria-label={`Konto ${account.displayName ?? account.name}`}
            aria-haspopup="menu"
            onClick={(event) => setAccountMenu(belowElement(event.currentTarget))}
          >
            {[...(account.displayName ?? account.name)][0]?.toUpperCase()}
          </button>
        )}
        {accountMenu && (
          <Menu
            anchor={accountMenu}
            label="Konto"
            onClose={() => setAccountMenu(null)}
            items={[
              { label: 'Profil', icon: 'user', onSelect: () => navigate(PROFILE_ROUTE) },
              { label: 'Von mir geteilt', icon: 'shared', onSelect: () => navigate(MY_SHARES_ROUTE) },
              { label: 'Aktivität', icon: 'recent', onSelect: () => navigate(ACTIVITY_ROUTE) },
              { label: 'Zugänge für KI und Geräte', icon: 'key', onSelect: () => navigate(ACCESS_ROUTE) },
              { label: 'App für Windows und Mac', icon: 'download', onSelect: () => navigate(SYNC_APP_ROUTE) },
              { label: 'Abmelden', icon: 'logout', onSelect: onLogout },
            ]}
          />
        )}
      </div>
    </header>
  )
}
