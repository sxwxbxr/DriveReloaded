import type { KeyboardEvent, MouseEvent } from 'react'
import type { DriveEntry } from '../../api/types'
import type { Point } from '../../shared/ui/menuPosition'

/** Was Liste und Raster an die Seite melden. Beide Ansichten teilen sich diese Handler. */
export interface EntryHandlers {
  onSelect: (entry: DriveEntry) => void
  onOpen: (entry: DriveEntry) => void
  onMenu: (entry: DriveEntry, at: Point) => void
  onDelete: (entry: DriveEntry) => void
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

/** Auf Touch-Geräten gibt es keinen Doppelklick, dort öffnet ein Tippen wie in Google Drive. */
export function entryClick(entry: DriveEntry, handlers: EntryHandlers): void {
  if (window.matchMedia?.('(pointer: coarse)').matches) handlers.onOpen(entry)
  else handlers.onSelect(entry)
}

export function entryKeyDown(event: KeyboardEvent, entry: DriveEntry, handlers: EntryHandlers): void {
  if (event.key === 'Enter') {
    event.preventDefault()
    handlers.onOpen(entry)
  } else if (event.key === 'Delete') {
    event.preventDefault()
    handlers.onDelete(entry)
  }
}
