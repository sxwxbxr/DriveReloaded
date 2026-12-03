import { useState } from 'react'
import { Link, useSearchParams } from 'react-router'
import type { Account } from '../../api/types'
import { ADMIN_ROUTE } from '../../app/routes'
import { Icon } from '../../shared/ui/Icon'
import { Menu } from '../../shared/ui/Menu'
import type { Point } from '../../shared/ui/menuPosition'
import { belowElement } from './entryEvents'
import { Logo } from '../../app/layout/Logo'
import styles from './Header.module.css'

export const SEARCH_PARAM = 'q'

export function Header({ account, onLogout }: { account: Account | null; onLogout: () => void }) {
  const [accountMenu, setAccountMenu] = useState<Point | null>(null)
  const [params, setParams] = useSearchParams()

  const onSearch = (value: string) => {
    const next = new URLSearchParams(params)
    if (value) next.set(SEARCH_PARAM, value)
    else next.delete(SEARCH_PARAM)
    setParams(next, { replace: true })
  }

  return (
    <header className={styles.header}>
      <Logo />
      <label className={styles.search}>
        <Icon name="search" />
        <input
          type="search"
          aria-label="In Drive suchen"
          placeholder="In Drive suchen"
          value={params.get(SEARCH_PARAM) ?? ''}
          onChange={(event) => onSearch(event.target.value)}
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
            title={account.name}
            aria-label={`Konto ${account.name}`}
            aria-haspopup="menu"
            onClick={(event) => setAccountMenu(belowElement(event.currentTarget))}
          >
            {account.name.slice(0, 1).toUpperCase()}
          </button>
        )}
        {accountMenu && (
          <Menu
            anchor={accountMenu}
            label="Konto"
            onClose={() => setAccountMenu(null)}
            items={[{ label: 'Abmelden', icon: 'logout', onSelect: onLogout }]}
          />
        )}
      </div>
    </header>
  )
}
