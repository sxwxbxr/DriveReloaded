import { IconButton } from '../../shared/ui/IconButton'
import { EntryIcon } from './EntryIcon'
import styles from './UploadPanel.module.css'
import type { UploadItem } from './useUploads'

export function UploadPanel({ items, onClose }: { items: UploadItem[]; onClose: () => void }) {
  if (items.length === 0) return null
  const running = items.filter((item) => item.status === 'running').length
  const count = running || items.length
  const files = count === 1 ? '1 Datei' : `${count} Dateien`

  return (
    <section role="status" aria-label="Uploads" className={styles.panel}>
      <header className={styles.header}>
        <span>{running ? `${files} wird hochgeladen` : `${files} hochgeladen`}</span>
        {running === 0 && <IconButton icon="close" label="Schliessen" onClick={onClose} />}
      </header>
      <ul className={styles.list}>
        {items.map((item) => (
          <li key={item.id} className={styles.item}>
            <EntryIcon entry={{ id: '', path: '', name: item.name, isDir: false, size: item.total, modified: 0 }} size={20} />
            <span className={styles.name}>{item.name}</span>
            {item.status === 'failed' ? (
              <span className={styles.failed}>Fehlgeschlagen</span>
            ) : (
              <progress className={styles.progress} max={item.total || 1} value={item.loaded} aria-label={item.name} />
            )}
          </li>
        ))}
      </ul>
    </section>
  )
}
