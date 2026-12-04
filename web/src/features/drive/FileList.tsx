import type { DriveEntry, EntryId } from '../../api/types'
import { formatBytes, formatModified } from '../../shared/lib/format'
import { IconButton } from '../../shared/ui/IconButton'
import { EntryIcon } from './EntryIcon'
import { belowElement, contextMenuPoint, entryClick, entryKeyDown, type EntryHandlers } from './entryEvents'
import styles from './FileList.module.css'
import { useLongPress } from './longPress'

interface FileListProps extends EntryHandlers {
  entries: DriveEntry[]
  selectedIds: ReadonlySet<EntryId>
  hasActions: boolean
}

export function FileList({ entries, selectedIds, hasActions, ...handlers }: FileListProps) {
  const pressProps = useLongPress((entry) => handlers.onSelect(entry, 'toggle'))
  return (
    <div className={styles.scroller}>
      <table className={styles.table} aria-label="Dateien">
        <thead>
          <tr>
            <th scope="col">Name</th>
            <th scope="col" className={styles.meta}>Geändert</th>
            <th scope="col" className={styles.meta}>Grösse</th>
            <th scope="col" className={styles.actions}>
              <span className="visually-hidden">Aktionen</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {entries.map((entry) => (
            <tr
              key={entry.id}
              aria-selected={selectedIds.has(entry.id)}
              className={styles.row}
              {...pressProps(entry)}
              onContextMenu={(event) => {
                event.preventDefault()
                handlers.onMenu(entry, contextMenuPoint(event))
              }}
            >
              <td>
                <button
                  type="button"
                  className={styles.name}
                  onClick={(event) => entryClick(event, entry, handlers)}
                  onDoubleClick={() => handlers.onOpen(entry)}
                  onKeyDown={(event) => entryKeyDown(event, entry, handlers)}
                >
                  <EntryIcon entry={entry} />
                  <span className={styles.label}>{entry.name}</span>
                </button>
                {entry.snippet && <Snippet text={entry.snippet} />}
              </td>
              <td className={styles.meta}>{entry.modified ? formatModified(entry.modified) : '–'}</td>
              <td className={styles.meta}>{entry.isDir ? '–' : formatBytes(entry.size)}</td>
              <td className={styles.actions}>
                {hasActions && (
                  <IconButton
                    icon="more"
                    label={`Aktionen für ${entry.name}`}
                    onClick={(event) => handlers.onMenu(entry, belowElement(event.currentTarget))}
                  />
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

/** Der Server markiert Treffer mit « »; ausserhalb des Namens, damit er der Name des Knopfs bleibt. */
function Snippet({ text }: { text: string }) {
  return (
    <p className={styles.snippet}>
      {text.split(/«([^»]*)»/).map((part, i) => (i % 2 ? <mark key={i}>{part}</mark> : part))}
    </p>
  )
}
