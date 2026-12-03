import { useState } from 'react'
import { Button } from '../../shared/ui/Button'
import { IconButton } from '../../shared/ui/IconButton'
import { EntryIcon } from './EntryIcon'
import styles from './UploadPanel.module.css'
import type { UploadItem } from './useUploads'

interface UploadPanelProps {
  items: UploadItem[]
  onCancel: (id: number) => void
  onRetry: (ids: number[]) => void
  onClose: () => void
}

export function UploadPanel({ items, onCancel, onRetry, onClose }: UploadPanelProps) {
  const [onlyFailed, setOnlyFailed] = useState(false)
  if (items.length === 0) return null
  const running = items.filter((item) => item.status === 'running').length
  const done = items.filter((item) => item.status === 'done' && !item.unchanged).length
  const unchanged = items.filter((item) => item.unchanged).length
  const failed = items.filter((item) => item.status === 'failed').length
  const retriable = items.filter((item) => item.status === 'failed' && item.retriable).map((item) => item.id)
  const filtering = onlyFailed && failed > 0
  const shown = filtering ? items.filter((item) => item.status === 'failed') : items

  return (
    <section role="status" aria-label="Uploads" className={styles.panel}>
      <header className={styles.header}>
        <span>{headline(running, done, failed, unchanged)}</span>
        {running === 0 && (
          <IconButton
            icon="close"
            label="Schliessen"
            onClick={() => {
              setOnlyFailed(false)
              onClose()
            }}
          />
        )}
      </header>
      {failed > 0 && (
        <div className={styles.toolbar}>
          {failed < items.length && (
            <Button className={styles.small} aria-pressed={filtering} onClick={() => setOnlyFailed(!filtering)}>
              Nur fehlgeschlagene
            </Button>
          )}
          {retriable.length > 1 && (
            <Button className={styles.small} onClick={() => onRetry(retriable)}>
              Alle erneut versuchen
            </Button>
          )}
        </div>
      )}
      <ul className={styles.list}>
        {shown.map((item) => (
          <li key={item.id} className={styles.item}>
            <EntryIcon entry={{ id: '', path: '', name: item.name, isDir: false, size: item.total, modified: 0 }} size={20} />
            <div className={styles.text}>
              <span className={styles.name} title={item.name}>
                {item.name}
              </span>
              {item.status === 'failed' && <span className={styles.failed}>{item.error}</span>}
              {item.status === 'canceled' && <span className={styles.failed}>Abgebrochen</span>}
              {item.status === 'running' && item.retry ? <span className={styles.waiting}>Wird erneut versucht…</span> : null}
              {item.unchanged && <span className={styles.waiting}>Unverändert, übersprungen</span>}
            </div>
            {(item.status === 'running' || item.status === 'done') && !item.retry && !item.unchanged && (
              <progress className={styles.progress} max={item.total || 1} value={item.loaded} aria-label={item.name} />
            )}
            {item.status === 'running' && <IconButton icon="close" label={`Upload ${item.name} abbrechen`} onClick={() => onCancel(item.id)} />}
            {item.status === 'failed' && item.retriable && (
              <IconButton icon="retry" label={`${item.name} erneut versuchen`} onClick={() => onRetry([item.id])} />
            )}
          </li>
        ))}
      </ul>
    </section>
  )
}

function headline(running: number, done: number, failed: number, unchanged: number): string {
  if (running) return `${fileCount(running)} ${running === 1 ? 'wird' : 'werden'} hochgeladen`
  if (failed) return `${fileCount(failed)} fehlgeschlagen`
  return unchanged ? `${fileCount(done)} hochgeladen, ${unchanged} unverändert` : `${fileCount(done)} hochgeladen`
}

function fileCount(count: number): string {
  return count === 1 ? '1 Datei' : `${count} Dateien`
}
