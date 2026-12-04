import type { DriveEntry } from '../../api/types'
import type { MenuItem } from '../../shared/ui/Menu'
import type { Section } from './sections'

export interface EntryCommands {
  open: (entry: DriveEntry) => void
  download: (entry: DriveEntry) => void
  rename: (entry: DriveEntry) => void
  move: (entry: DriveEntry) => void
  share: (entry: DriveEntry) => void
  trash: (entry: DriveEntry) => void
  restore: (entry: DriveEntry) => void
  versions: (entry: DriveEntry) => void
  favorite: (entry: DriveEntry, on: boolean) => void
  /** Nur für Admins gesetzt. */
  toLibrary?: (entry: DriveEntry) => void
}

/** Menüeinträge für einen Eintrag, abhängig davon, was der Bereich erlaubt. */
export function entryMenu(section: Section, entry: DriveEntry, commands: EntryCommands): MenuItem[] {
  const { browse, edit, restore } = section.capabilities
  if (restore) return [{ label: 'Wiederherstellen', icon: 'recent', onSelect: () => commands.restore(entry) }]

  const items: MenuItem[] = []
  if (entry.isDir && browse) items.push({ label: 'Öffnen', icon: 'folder', onSelect: () => commands.open(entry) })
  items.push({ label: 'Herunterladen', icon: 'download', onSelect: () => commands.download(entry) })
  const favorites = section.id === 'favorites'
  items.push({ label: favorites ? 'Aus Favoriten entfernen' : 'Zu Favoriten', icon: 'star', onSelect: () => commands.favorite(entry, !favorites) })
  if (edit && isOwn(entry)) items.push({ label: 'Teilen', icon: 'shared', onSelect: () => commands.share(entry) })
  const { toLibrary } = commands
  if (toLibrary && edit && entry.isDir && isOwn(entry)) items.push({ label: 'In Bibliothek umwandeln', icon: 'libraries', onSelect: () => toLibrary(entry) })
  if (edit) {
    items.push({ label: 'Umbenennen', icon: 'edit', onSelect: () => commands.rename(entry) })
    items.push({ label: 'Verschieben', icon: 'folder', onSelect: () => commands.move(entry) })
    if (!entry.isDir) items.push({ label: 'Versionen', icon: 'recent', onSelect: () => commands.versions(entry) })
    items.push('separator', { label: 'In den Papierkorb', icon: 'trash', onSelect: () => commands.trash(entry) })
  }
  return items
}

/** Teilen geht nur mit Eigenem: nicht im Tresor, nicht in Bibliotheken (`@…`) oder fremden Freigaben (`~…`). */
function isOwn(entry: DriveEntry): boolean {
  return !entry.vault && !/^[@~]/.test(entry.path)
}
