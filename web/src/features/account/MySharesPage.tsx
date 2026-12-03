import { useState } from 'react'
import type { OutgoingShare } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import { formatModified } from '../../shared/lib/format'
import { useLoad } from '../../shared/lib/useLoad'
import { Button } from '../../shared/ui/Button'
import { Card } from '../../shared/ui/Card'
import { Dialog, DialogActions } from '../../shared/ui/Dialog'
import styles from './AccessPage.module.css'

const PERMISSIONS = { read: 'Lesen', write: 'Lesen und schreiben' } as const

/** Eigene ausgehende Freigaben mit Beenden. */
export function MySharesPage() {
  const api = useApi()
  const [loaded, reload] = useLoad(() => api.listShares(), 'shares')
  const [ending, setEnding] = useState<OutgoingShare | null>(null)
  const [failed, setFailed] = useState(false)

  const end = async (id: string) => {
    setEnding(null)
    setFailed(false)
    await api.endShare(id).catch(() => setFailed(true))
    reload()
  }

  return (
    <Card title="Von mir geteilt" wide>
      {loaded.status === 'error' && <p role="alert">Freigaben nicht verfügbar</p>}
      {failed && <p role="alert">Freigabe konnte nicht beendet werden</p>}
      {loaded.status === 'ready' && loaded.data.length === 0 && <p className={styles.muted}>Nichts geteilt</p>}
      {loaded.status === 'ready' && loaded.data.length > 0 && (
        <div className={styles.scroller}>
          <table className={styles.table}>
            <thead>
              <tr>
                <th scope="col">Eintrag</th>
                <th scope="col">Mit</th>
                <th scope="col">Rechte</th>
                <th scope="col">Seit</th>
                <th scope="col">
                  <span className="visually-hidden">Aktion</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {loaded.data.map((share) => (
                <tr key={share.id}>
                  <th scope="row">{share.path}</th>
                  <td>{share.userName}</td>
                  <td>{PERMISSIONS[share.permission]}</td>
                  <td className={styles.muted}>{formatModified(share.createdAt)}</td>
                  <td className={styles.end}>
                    <Button aria-label={`Freigabe ${share.path} für ${share.userName} beenden`} onClick={() => setEnding(share)}>
                      Beenden
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {ending && (
        <Dialog title={`Freigabe für ${ending.userName} beenden?`} onClose={() => setEnding(null)}>
          <DialogActions>
            <Button onClick={() => setEnding(null)}>Abbrechen</Button>
            <Button variant="primary" onClick={() => end(ending.id)}>
              Beenden
            </Button>
          </DialogActions>
        </Dialog>
      )}
    </Card>
  )
}
