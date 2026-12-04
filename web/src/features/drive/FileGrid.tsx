import { useState } from 'react'
import type { DriveEntry, EntryId } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import { IconButton } from '../../shared/ui/IconButton'
import { EntryIcon } from './EntryIcon'
import { belowElement, contextMenuPoint, entryClick, entryKeyDown, type EntryHandlers } from './entryEvents'
import styles from './FileGrid.module.css'
import { useLongPress } from './longPress'

interface FileGridProps extends EntryHandlers {
  entries: DriveEntry[]
  selectedIds: ReadonlySet<EntryId>
  hasActions: boolean
}

export function FileGrid({ entries, selectedIds, hasActions, ...handlers }: FileGridProps) {
  const pressProps = useLongPress((entry) => handlers.onSelect(entry, 'toggle'))
  return (
    <ul className={styles.grid} aria-label="Dateien">
      {entries.map((entry) => (
        <li key={entry.id} className={styles.item} {...pressProps(entry)}>
          <button
            type="button"
            aria-pressed={selectedIds.has(entry.id)}
            className={styles.card}
            onClick={(event) => entryClick(event, entry, handlers)}
            onDoubleClick={() => handlers.onOpen(entry)}
            onKeyDown={(event) => entryKeyDown(event, entry, handlers)}
            onContextMenu={(event) => {
              event.preventDefault()
              handlers.onMenu(entry, contextMenuPoint(event))
            }}
          >
            <span className={styles.thumb}>
              <Thumbnail entry={entry} />
            </span>
            <span className={styles.name}>{entry.name}</span>
          </button>
          {hasActions && (
            <IconButton
              icon="more"
              label={`Aktionen für ${entry.name}`}
              className={styles.more}
              onClick={(event) => handlers.onMenu(entry, belowElement(event.currentTarget))}
            />
          )}
        </li>
      ))}
    </ul>
  )
}

/** Vorschaubild, sonst (kein Bild, Fehler, 404) das Symbol. */
function Thumbnail({ entry }: { entry: DriveEntry }) {
  const url = useApi().thumbnailUrl(entry, 256)
  // Je Adresse merken: nach einer Änderung (neue rev) wird es erneut versucht.
  const [failedUrl, setFailedUrl] = useState<string | null>(null)
  if (!url || url === failedUrl) return <EntryIcon entry={entry} size={48} />
  return <img className={styles.image} src={url} alt="" loading="lazy" decoding="async" onError={() => setFailedUrl(url)} />
}
