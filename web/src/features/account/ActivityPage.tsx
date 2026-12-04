import { useState } from 'react'
import { ACTIVITY_PAGE_SIZE, type Activity } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import { formatModified, formatTime } from '../../shared/lib/format'
import { parentOf } from '../../shared/lib/paths'
import { useLoad } from '../../shared/lib/useLoad'
import { Button } from '../../shared/ui/Button'
import { Card } from '../../shared/ui/Card'
import styles from './AccessPage.module.css'

const VIA: Record<Activity['via'], string> = { session: 'Web', mcp: 'KI', device: 'Gerät' }

/** Eigene Änderungen der letzten 90 Tage, seitenweise nachgeladen. */
export function ActivityPage() {
  const api = useApi()
  const [first] = useLoad(() => api.listActivity(), 'activity')
  const [older, setOlder] = useState<Activity[]>([])
  const [lastPage, setLastPage] = useState<number | null>(null)
  const [loading, setLoading] = useState(false)
  const [failed, setFailed] = useState(false)

  if (first.status === 'loading') return <Card title="Aktivität" wide busy>{null}</Card>
  const items = first.status === 'ready' ? [...first.data, ...older] : []
  const more = (lastPage ?? items.length) >= ACTIVITY_PAGE_SIZE

  const loadMore = async () => {
    setLoading(true)
    setFailed(false)
    try {
      const page = await api.listActivity(items.at(-1)?.id)
      setOlder((current) => [...current, ...page])
      setLastPage(page.length)
    } catch {
      setFailed(true)
    } finally {
      setLoading(false)
    }
  }

  return (
    <Card title="Aktivität" wide>
      {first.status === 'error' && <p role="alert">Aktivität nicht verfügbar</p>}
      {first.status === 'ready' && items.length === 0 && <p className={styles.muted}>Noch keine Änderungen</p>}
      {items.length > 0 && (
        <div className={styles.scroller}>
          <table className={styles.table}>
            <thead>
              <tr>
                <th scope="col">Eintrag</th>
                <th scope="col">Was</th>
                <th scope="col">Über</th>
                <th scope="col">Wann</th>
              </tr>
            </thead>
            <tbody>
              {items.map((activity) => (
                <tr key={activity.id}>
                  <th scope="row">{activity.path}</th>
                  <td>{describe(activity)}</td>
                  <td>{VIA[activity.via] ?? activity.via}</td>
                  <td className={styles.muted}>
                    {formatModified(activity.at)}, {formatTime(activity.at)}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {failed && <p role="alert">Ältere Einträge nicht verfügbar</p>}
      {first.status === 'ready' && more && (
        <Button disabled={loading} onClick={loadMore}>
          Ältere laden
        </Button>
      )}
    </Card>
  )
}

function describe({ action, path, to }: Activity): string {
  switch (action) {
    case 'upload':
      return 'Hochgeladen'
    case 'create_folder':
      return 'Ordner erstellt'
    case 'move':
      if (to === null) return 'Verschoben'
      return parentOf(to) === parentOf(path) ? `Umbenannt in ${to.split('/').pop()}` : `Verschoben nach ${parentOf(to) || 'Meine Ablage'}`
    case 'delete':
      return 'Gelöscht'
    case 'restore':
      return 'Wiederhergestellt'
    case 'restore_version':
      return 'Version wiederhergestellt'
    case 'share':
      return `Geteilt mit ${to ?? '?'}`
    case 'unshare':
      return `Freigabe für ${to ?? '?'} beendet`
    default:
      // Neue Aktionen vom Server erscheinen roh statt gar nicht.
      return action
  }
}
