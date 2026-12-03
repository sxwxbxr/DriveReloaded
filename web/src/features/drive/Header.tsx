import { Link, useSearchParams } from 'react-router'
import type { Account } from '../../api/types'
import { ADMIN_ROUTE } from '../../app/routes'
import { Icon } from '../../shared/ui/Icon'
import { Logo } from '../../app/layout/Logo'
import styles from './Header.module.css'

export const SEARCH_PARAM = 'q'

export function Header({ account }: { account: Account | null }) {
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
          <span className={styles.avatar} title={account.name} aria-label={account.name}>
            {account.name.slice(0, 1).toUpperCase()}
          </span>
        )}
      </div>
    </header>
  )
}
