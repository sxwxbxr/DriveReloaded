import type { KeyboardEvent, MouseEvent } from 'react'
import type { DriveEntry } from '../../api/types'
import type { Point } from '../../shared/ui/menuPosition'
import type { SelectMode } from './selection'

/** Was Liste und Raster an die Seite melden. Beide Ansichten teilen sich diese Handler. */
export interface EntryHandlers {
  onSelect: (entry: DriveEntry, mode: SelectMode) => void
  onSelectAll: () => void
  onSelectNone: () => void
  onOpen: (entry: DriveEntry) => void
  onMenu: (entry: DriveEntry, at: Point) => void
  onDelete: (entry: DriveEntry) => void
  /** Auf Touch-Geräten: es ist schon etwas ausgewählt, Tippen wählt dann weiter statt zu öffnen. */
  selecting: boolean
}

export function isTouchScreen(): boolean {
  return window.matchMedia?.('(pointer: coarse)').matches ?? false
}

/**
 * Rechtsklick öffnet das Menü an der Mausposition. Per Tastatur (Menütaste, Shift+F10)
 * liefert der Browser keine Mausposition, dann geht es an der Ecke des Elements auf.
 */
export function contextMenuPoint(event: MouseEvent<HTMLElement>): Point {
  if (event.clientX !== 0 || event.clientY !== 0) return { x: event.clientX, y: event.clientY }
  const rect = event.currentTarget.getBoundingClientRect()
  return { x: rect.left + 24, y: rect.bottom }
}

export function belowElement(element: HTMLElement): Point {
  const rect = element.getBoundingClientRect()
  return { x: rect.right - 220, y: rect.bottom + 4 }
}

/** Auf Touch-Geräten gibt es keinen Doppelklick, dort öffnet ein Tippen wie in Google Drive; während einer Auswahl schaltet es um. */
export function entryClick(event: MouseEvent, entry: DriveEntry, handlers: EntryHandlers): void {
  const mode = selectMode(event)
  if (mode !== 'single' || !isTouchScreen()) handlers.onSelect(entry, mode)
  else if (handlers.selecting) handlers.onSelect(entry, 'toggle')
  else handlers.onOpen(entry)
}

function selectMode(event: MouseEvent | KeyboardEvent): SelectMode {
  if (event.shiftKey) return 'range'
  return event.ctrlKey || event.metaKey ? 'toggle' : 'single'
}

export function entryKeyDown(event: KeyboardEvent, entry: DriveEntry, handlers: EntryHandlers): void {
  if (event.key === 'Enter') {
    event.preventDefault()
    handlers.onOpen(entry)
  } else if (event.key === 'Delete') {
    event.preventDefault()
    handlers.onDelete(entry)
  } else if (event.key === ' ' && (event.ctrlKey || event.metaKey || event.shiftKey)) {
    // Tastatur-Gegenstück zu Strg- und Umschalt-Klick; Leertaste allein klickt wie gewohnt.
    event.preventDefault()
    handlers.onSelect(entry, selectMode(event))
  } else if (event.key === 'a' && (event.ctrlKey || event.metaKey)) {
    event.preventDefault()
    handlers.onSelectAll()
  } else if (event.key === 'Escape') {
    handlers.onSelectNone()
  }
}
