import type { DriveEntry, EntryId } from '../../api/types'

/** Klick ersetzt die Auswahl, Strg/Cmd schaltet um, Umschalt wählt den Bereich ab dem Anker. */
export type SelectMode = 'single' | 'toggle' | 'range'

export interface Selection {
  ids: ReadonlySet<EntryId>
  anchor: EntryId | null
}

export const EMPTY_SELECTION: Selection = { ids: new Set(), anchor: null }

export function nextSelection(entries: DriveEntry[], current: Selection, id: EntryId, mode: SelectMode): Selection {
  if (mode === 'single') return { ids: new Set([id]), anchor: id }
  if (mode === 'toggle') {
    const ids = new Set(current.ids)
    if (ids.has(id)) ids.delete(id)
    else ids.add(id)
    return { ids, anchor: id }
  }
  const from = entries.findIndex((e) => e.id === current.anchor)
  const to = entries.findIndex((e) => e.id === id)
  // Ohne Anker (oder nicht mehr sichtbar) beginnt der Bereich beim angeklickten Eintrag.
  if (from < 0) return { ids: new Set([id]), anchor: id }
  const [start, end] = from < to ? [from, to] : [to, from]
  return { ids: new Set(entries.slice(start, end + 1).map((e) => e.id)), anchor: current.anchor }
}
