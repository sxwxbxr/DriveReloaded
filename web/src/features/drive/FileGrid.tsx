import type { DriveEntry, EntryId } from '../../api/types'
import { EntryIcon } from './EntryIcon'
import { contextMenuPoint, entryKeyDown, type EntryHandlers } from './entryEvents'
import styles from './FileGrid.module.css'

interface FileGridProps extends EntryHandlers {
  entries: DriveEntry[]
  selectedId: EntryId | null
}

export function FileGrid({ entries, selectedId, ...handlers }: FileGridProps) {
  return (
    <ul className={styles.grid} aria-label="Dateien">
      {entries.map((entry) => (
        <li key={entry.id}>
          <button
            type="button"
            aria-pressed={entry.id === selectedId}
            className={styles.card}
            onClick={() => handlers.onSelect(entry)}
            onDoubleClick={() => handlers.onOpen(entry)}
            onKeyDown={(event) => entryKeyDown(event, entry, handlers)}
            onContextMenu={(event) => {
              event.preventDefault()
              handlers.onMenu(entry, contextMenuPoint(event))
            }}
          >
            <span className={styles.thumb}>
              <EntryIcon entry={entry} size={48} />
            </span>
            <span className={styles.name}>{entry.name}</span>
          </button>
        </li>
      ))}
    </ul>
  )
}
