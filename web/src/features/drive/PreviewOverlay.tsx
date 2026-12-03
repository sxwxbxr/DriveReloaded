import { useEffect } from 'react'
import type { DriveEntry } from '../../api/types'
import { IconButton } from '../../shared/ui/IconButton'
import { EntryIcon } from './EntryIcon'
import styles from './PreviewOverlay.module.css'

interface PreviewOverlayProps {
  entry: DriveEntry
  onDownload: () => void
  onClose: () => void
}

/** Vollbild-Vorschau. Inhalte (Bild, PDF, Video) folgen, sobald der Server sie ausliefert. */
export function PreviewOverlay({ entry, onDownload, onClose }: PreviewOverlayProps) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => event.key === 'Escape' && onClose()
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onClose])

  return (
    <div role="dialog" aria-modal="true" aria-label={entry.name} className={styles.overlay}>
      <div className={styles.bar}>
        <IconButton icon="close" label="Schliessen" size="l" className={styles.button} onClick={onClose} autoFocus />
        <span className={styles.name}>{entry.name}</span>
        <IconButton icon="download" label="Herunterladen" size="l" className={styles.download} onClick={onDownload} />
      </div>
      <div className={styles.stage}>
        <div className={styles.placeholder}>
          <EntryIcon entry={entry} size={96} />
        </div>
      </div>
    </div>
  )
}
