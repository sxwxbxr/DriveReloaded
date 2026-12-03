import { useState } from 'react'
import type { SessionKind } from '../../api/adminTypes'
import { useAdminApi } from '../../app/AdminApiContext'
import { formatModified, formatTime } from '../../shared/lib/format'
import { useLoad } from '../../shared/lib/useLoad'
import { Button } from '../../shared/ui/Button'
import { Card } from '../../shared/ui/Card'
import styles from './AdminPage.module.css'

const KIND_LABELS: Record<SessionKind, string> = { web: 'Web', webdav: 'WebDAV', sync: 'Sync', mcp: 'KI (MCP)' }

/** Ohne `user` alle Sitzungen (Verwaltung), mit `user` nur dessen eigene (Profil; der Server liefert Admins alle). */
export function SessionsCard({ user }: { user?: string }) {
  const api = useAdminApi()
  const [loaded, reload] = useLoad(() => api.sessions().then((all) => (user === undefined ? all : all.filter((s) => s.user === user))), `sessions:${user ?? ''}`)
  const [failed, setFailed] = useState(false)

  const end = async (id: string) => {
    setFailed(false)
    await api.endSession(id).catch(() => setFailed(true))
    reload()
  }

  return (
    <Card title="Verbunden" wide busy={loaded.status === 'loading'}>
      {loaded.status === 'error' && <p role="alert">Sitzungen nicht verfügbar</p>}
      {loaded.status === 'ready' && loaded.data.length === 0 && <p className={styles.muted}>Niemand verbunden</p>}
      {failed && <p role="alert">Sitzung konnte nicht beendet werden</p>}
      {loaded.status === 'ready' && loaded.data.length > 0 && (
        <div className={styles.scroller}>
          <table className={styles.table}>
            <thead>
              <tr>
                {user === undefined && <th scope="col">Nutzer</th>}
                <th scope="col">Art</th>
                <th scope="col">Gerät</th>
                <th scope="col">Zuletzt</th>
                <th scope="col">
                  <span className="visually-hidden">Aktion</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {loaded.data.map((session) => (
                <tr key={session.id}>
                  {user === undefined && <th scope="row">{session.user}</th>}
                  <td>{KIND_LABELS[session.kind]}</td>
                  <td>{session.device ?? '–'}</td>
                  <td className={styles.muted}>
                    {formatModified(session.lastSeenAt)} {formatTime(session.lastSeenAt)}
                  </td>
                  <td className={styles.num}>
                    {/* Die eigene Sitzung beenden hiesse sich selbst abmelden; dafür gibt es „Abmelden“. */}
                    {session.current ? (
                      <span className={styles.muted}>Dieses Gerät</span>
                    ) : (
                      <Button aria-label={`Sitzung ${session.device ?? session.id} beenden`} onClick={() => end(session.id)}>
                        Beenden
                      </Button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Card>
  )
}
