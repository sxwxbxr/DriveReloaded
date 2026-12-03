import type { UsageItem } from '../../api/adminTypes'
import { useAdminApi } from '../../app/AdminApiContext'
import { formatBytes } from '../../shared/lib/format'
import { useLoad } from '../../shared/lib/useLoad'
import { Card } from '../../shared/ui/Card'
import styles from './AdminPage.module.css'

const KIND_LABELS: Record<UsageItem['kind'], string> = {
  user: 'Nutzer',
  library: 'Bibliothek',
  trash: 'Papierkorb',
  versions: 'Versionen',
  other: 'Sonstiges',
}

/** Belegung je Bereich; die Balken sind am grössten Bereich gemessen. */
export function UsageCard() {
  const api = useAdminApi()
  const [loaded] = useLoad(() => api.usage(), 'usage')

  return (
    <Card title="Belegung" busy={loaded.status === 'loading'}>
      {loaded.status === 'error' && <p role="alert">Belegung nicht verfügbar</p>}
      {loaded.status === 'ready' && (
        <ul className={styles.usage}>
          {loaded.data.map((item) => (
            <li key={`${item.kind}:${item.name}`} className={styles.usageItem}>
              <span>
                {item.name}
                {KIND_LABELS[item.kind] !== item.name && <span className={styles.usageKind}>{KIND_LABELS[item.kind]}</span>}
              </span>
              <span className={styles.usageBytes}>{formatBytes(item.bytes)}</span>
              <meter
                className={styles.meter}
                min={0}
                max={loaded.data[0]?.bytes ?? 0}
                value={item.bytes}
                aria-label={item.name}
              />
            </li>
          ))}
        </ul>
      )}
    </Card>
  )
}
