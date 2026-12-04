import type { DriveEntry, EntryId } from '../../api/types'
import type { EntryHandlers } from './entryEvents'
import { FileGrid } from './FileGrid'
import styles from './PhotoTimeline.module.css'

interface PhotoTimelineProps extends EntryHandlers {
  /** Neueste Aufnahme zuerst, wie vom Server. */
  photos: DriveEntry[]
  selectedIds: ReadonlySet<EntryId>
  hasActions: boolean
}

const monthYear = new Intl.DateTimeFormat('de-CH', { month: 'long', year: 'numeric', timeZone: 'UTC' })

/** Fotos nach Aufnahmemonat, je Monat ein Raster. */
export function PhotoTimeline({ photos, ...grid }: PhotoTimelineProps) {
  const months = new Map<string, DriveEntry[]>()
  for (const photo of photos) {
    const month = (photo.takenOn ?? '').slice(0, 7)
    const group = months.get(month)
    if (group) group.push(photo)
    else months.set(month, [photo])
  }
  return [...months].map(([month, entries]) => (
    <section key={month} className={styles.month} aria-labelledby={`monat-${month}`}>
      <h2 id={`monat-${month}`} className={styles.heading}>
        {month ? monthYear.format(new Date(`${month}-01T00:00:00Z`)) : 'Ohne Datum'}
      </h2>
      <FileGrid entries={entries} {...grid} />
    </section>
  ))
}
