import { IconButton } from '../../shared/ui/IconButton'
import { EntryIcon } from './EntryIcon'
import styles from './UploadPanel.module.css'
import type { UploadItem } from './useUploads'

interface UploadPanelProps {
  items: UploadItem[]
  onCancel: (id: number) => void
  onClose: () => void
}

export function UploadPanel({ items, onCancel, onClose }: UploadPanelProps) {
  if (items.length === 0) return null
  const running = items.filter((item) => item.status === 'running').length
  const done = items.filter((item) => item.status === 'done').length

  return (
    <section role="status" aria-label="Uploads" className={styles.panel}>
      <header className={styles.header}>
        <span>{running ? `${fileCount(running)} wird hochgeladen` : `${fileCount(done)} hochgeladen`}</span>
        {running === 0 && <IconButton icon="close" label="Schliessen" onClick={onClose} />}
      </header>
      <ul className={styles.list}>
        {items.map((item) => (
          <li key={item.id} className={styles.item}>
            <EntryIcon entry={{ id: '', path: '', name: item.name, isDir: false, size: item.total, modified: 0 }} size={20} />
            <span className={styles.name}>{item.name}</span>
            {item.status === 'failed' && <span className={styles.failed}>{item.error}</span>}
            {item.status === 'canceled' && <span className={styles.failed}>Abgebrochen</span>}
            {(item.status === 'running' || item.status === 'done') && (
              <progress className={styles.progress} max={item.total || 1} value={item.loaded} aria-label={item.name} />
            )}
            {item.status === 'running' && <IconButton icon="close" label={`Upload ${item.name} abbrechen`} onClick={() => onCancel(item.id)} />}
          </li>
        ))}
      </ul>
    </section>
  )
}

function fileCount(count: number): string {
  return count === 1 ? '1 Datei' : `${count} Dateien`
}
