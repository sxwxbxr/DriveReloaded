import { useState } from 'react'
import type { DriveEntry, FileVersion } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import { errorMessage } from '../../shared/lib/errorMessage'
import { formatBytes, formatDateTime } from '../../shared/lib/format'
import { useLoad } from '../../shared/lib/useLoad'
import { Button } from '../../shared/ui/Button'
import { Dialog, DialogActions } from '../../shared/ui/Dialog'
import formStyles from '../../shared/ui/NameDialog.module.css'
import styles from './VersionsDialog.module.css'

interface VersionsDialogProps {
  entry: DriveEntry
  onRestore: (version: FileVersion) => void
  onClose: () => void
}

/** Frühere Fassungen einer Datei: benennen (beim Verlassen des Felds gespeichert) und wiederherstellen. */
export function VersionsDialog({ entry, onRestore, onClose }: VersionsDialogProps) {
  const api = useApi()
  const [versions, reload] = useLoad(() => api.listVersions(entry), entry.id)
  const [error, setError] = useState<string | null>(null)

  const label = async (version: FileVersion, value: string) => {
    const next = value.trim()
    if (next === (version.label ?? '')) return
    setError(null)
    try {
      await api.labelVersion(version.id, next)
    } catch (failure) {
      setError(errorMessage(failure, 'Name nicht gespeichert'))
    }
    reload()
  }

  return (
    <Dialog title={`Versionen von „${entry.name}“`} onClose={onClose}>
      {versions.status === 'error' && <p role="alert" className={formStyles.error}>{errorMessage(versions.error, 'Versionen nicht geladen')}</p>}
      {versions.status === 'ready' && versions.data.length === 0 && <p className={styles.empty}>Keine früheren Versionen</p>}
      {versions.status === 'ready' && versions.data.length > 0 && (
        <ul className={styles.list}>
          {versions.data.map((version) => {
            const when = formatDateTime(version.createdAt)
            return (
              <li key={version.id} className={styles.version}>
                <input
                  aria-label={`Name der Version vom ${when}`}
                  className={formStyles.input}
                  defaultValue={version.label ?? ''}
                  placeholder={when}
                  maxLength={200}
                  onBlur={(e) => {
                    e.target.value = e.target.value.trim()
                    void label(version, e.target.value)
                  }}
                  onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
                />
                <span className={styles.meta}>
                  {version.label ? `${when}, ` : ''}
                  {formatBytes(version.size)}
                </span>
                <Button aria-label={`Version vom ${when} wiederherstellen`} onClick={() => onRestore(version)}>
                  Wiederherstellen
                </Button>
              </li>
            )
          })}
        </ul>
      )}
      {error && <p role="alert" className={formStyles.error}>{error}</p>}
      <DialogActions>
        <Button onClick={onClose}>Schliessen</Button>
      </DialogActions>
    </Dialog>
  )
}
