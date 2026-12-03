import { useSearchParams } from 'react-router'
import { Icon } from '../../shared/ui/Icon'
import { Logo } from '../../app/layout/Logo'
import styles from './Header.module.css'

export const SEARCH_PARAM = 'q'

export function Header() {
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
        <span className={styles.avatar} title="Seya" aria-label="Seya">
          S
        </span>
      </div>
    </header>
  )
}
