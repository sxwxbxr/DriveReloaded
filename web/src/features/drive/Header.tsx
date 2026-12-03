import { useEffect, useState } from 'react'
import { Link, useSearchParams } from 'react-router'
import type { Account } from '../../api/types'
import { ADMIN_ROUTE } from '../../app/routes'
import { Icon } from '../../shared/ui/Icon'
import { Logo } from '../../app/layout/Logo'
import styles from './Header.module.css'

export const SEARCH_PARAM = 'q'
/** Erst nach einer Tipp-Pause suchen, damit nicht jeder Buchstabe eine Anfrage an den Pi auslöst. */
export const SEARCH_DELAY_MS = 300

export function Header({ account }: { account: Account | null }) {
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
          <span className={styles.avatar} title={account.name} aria-label={account.name}>
            {account.name.slice(0, 1).toUpperCase()}
          </span>
        )}
      </div>
    </header>
  )
}
