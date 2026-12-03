import { useState } from 'react'
import type { AreaErrors, ErrorArea, ErrorWindow } from '../../api/adminTypes'
import { useAdminApi } from '../../app/AdminApiContext'
import { formatCount, formatRate, formatTime } from '../../shared/lib/format'
import { useLoad } from '../../shared/lib/useLoad'
import { Card } from '../../shared/ui/Card'
import styles from './AdminPage.module.css'

const AREA_LABELS: Record<ErrorArea, string> = {
  web: 'Web', webdav: 'WebDAV', sync: 'Sync', mcp: 'KI (MCP)', upload: 'Upload', download: 'Download',
}
const WINDOWS: [ErrorWindow, string][] = [['24h', '24 h'], ['7d', '7 Tage']]
/** Ab dieser Quote wird eine Zeile hervorgehoben. */
const WARN_RATE = 0.005

export function ErrorCards() {
  const api = useAdminApi()
  const [range, setRange] = useState<ErrorWindow>('24h')
  const [loaded] = useLoad(() => api.errors(range), range)
  const data = loaded.status === 'ready' ? loaded.data : null

  const toggle = (
    <div role="group" aria-label="Zeitraum" className={styles.segments}>
      {WINDOWS.map(([value, label]) => (
        <button key={value} type="button" aria-pressed={range === value} onClick={() => setRange(value)}>
          {label}
        </button>
      ))}
    </div>
  )

  return (
    <>
      <Card title="Fehlerquote" aside={toggle} wide busy={loaded.status === 'loading'}>
        {loaded.status === 'error' && <p role="alert">Fehlerquoten nicht verfügbar</p>}
        {data && <ErrorTable areas={data.areas} />}
      </Card>
      <Card title="Sonstige Fehler" wide busy={loaded.status === 'loading'}>
        {data?.recent.length === 0 && <p className={styles.muted}>Keine Fehler</p>}
        {data && data.recent.length > 0 && (
          <ul className={styles.log}>
            {data.recent.map((error) => (
              <li key={`${error.at}-${error.code}`}>
                <span>{error.message}</span>
                <span className={styles.muted}>{AREA_LABELS[error.area as ErrorArea] ?? error.area}</span>
                <time dateTime={new Date(error.at * 1000).toISOString()} className={styles.muted}>
                  {formatTime(error.at)}
                </time>
              </li>
            ))}
          </ul>
        )}
      </Card>
    </>
  )
}

function ErrorTable({ areas }: { areas: AreaErrors[] }) {
  return (
    <div className={styles.scroller}>
      <table className={styles.table}>
        <thead>
          <tr>
            <th scope="col">Bereich</th>
            <th scope="col" className={styles.num}>Anfragen</th>
            <th scope="col" className={styles.num}>Fehler</th>
            <th scope="col" className={styles.num}>Quote</th>
          </tr>
        </thead>
        <tbody>
          {areas.map((row) => (
            <tr key={row.area} className={row.requests > 0 && row.errors / row.requests >= WARN_RATE ? styles.warnRow : undefined}>
              <th scope="row">{AREA_LABELS[row.area]}</th>
              <td className={styles.num}>{formatCount(row.requests)}</td>
              <td className={styles.num}>{formatCount(row.errors)}</td>
              <td className={styles.num}>{formatRate(row.errors, row.requests)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}
