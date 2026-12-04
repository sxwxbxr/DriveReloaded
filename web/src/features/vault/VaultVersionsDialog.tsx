import { useVaultApi } from '../../app/VaultApiContext'
import { formatBytes, formatDateTime } from '../../shared/lib/format'
import { useLoad } from '../../shared/lib/useLoad'
import { Button } from '../../shared/ui/Button'
import { Dialog, DialogActions } from '../../shared/ui/Dialog'
import formStyles from '../../shared/ui/NameDialog.module.css'
import styles from '../drive/VersionsDialog.module.css'
import { vaultErrorMessage } from './vaultErrors'

interface VaultVersionsDialogProps {
  vaultId: string
  onRestore: (rev: string) => void
  onClose: () => void
}

/** Frühere Stände des Tresors (30 Tage); der erste ist der aktuelle und wird nicht angeboten. */
export function VaultVersionsDialog({ vaultId, onRestore, onClose }: VaultVersionsDialogProps) {
  const api = useVaultApi()
  const [versions] = useLoad(() => api.listDirectoryVersions(vaultId), vaultId)
  const earlier = versions.status === 'ready' ? versions.data.slice(1) : []

  return (
    <Dialog title="Frühere Stände des Tresors" onClose={onClose}>
      <p className={styles.empty}>Seither hinzugefügte Dateien verschwinden, lassen sich aber über diesen Dialog zurückholen.</p>
      {versions.status === 'error' && <p role="alert" className={formStyles.error}>{vaultErrorMessage(versions.error, 'Stände nicht geladen')}</p>}
      {versions.status === 'ready' && earlier.length === 0 && <p className={styles.empty}>Keine früheren Stände</p>}
      {earlier.length > 0 && (
        <ul className={styles.list}>
          {earlier.map((version) => {
            const when = formatDateTime(version.createdAt)
            return (
              <li key={version.id} className={styles.version}>
                <span>{when}</span>
                <Button aria-label={`Stand vom ${when} wiederherstellen`} onClick={() => onRestore(version.id)}>
                  Wiederherstellen
                </Button>
                <span className={styles.meta}>{formatBytes(version.size)}</span>
              </li>
            )
          })}
        </ul>
      )}
      <DialogActions>
        <Button onClick={onClose}>Schliessen</Button>
      </DialogActions>
    </Dialog>
  )
}
