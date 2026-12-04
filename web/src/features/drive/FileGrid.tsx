import type { DriveEntry, EntryId } from '../../api/types'
import { IconButton } from '../../shared/ui/IconButton'
import { EntryIcon } from './EntryIcon'
import { belowElement, contextMenuPoint, entryClick, entryKeyDown, type EntryHandlers } from './entryEvents'
import styles from './FileGrid.module.css'

interface FileGridProps extends EntryHandlers {
  entries: DriveEntry[]
  selectedIds: ReadonlySet<EntryId>
  hasActions: boolean
}

export function FileGrid({ entries, selectedIds, hasActions, ...handlers }: FileGridProps) {
  return (
    <ul className={styles.grid} aria-label="Dateien">
      {entries.map((entry) => (
        <li key={entry.id} className={styles.item}>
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
              <EntryIcon entry={entry} size={48} />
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
