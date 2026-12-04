import type { DriveApi } from '../../api/DriveApi'
import type { DriveEntry, TrashedEntry } from '../../api/types'
import { ROUTES, type SectionId } from '../../app/routes'
import type { IconName } from '../../shared/ui/Icon'

export interface Section {
  id: SectionId | 'search'
  title: string
  icon: IconName
  route: string
  /** `scope` ist der Ordner in der Ablage oder der Suchbegriff, sonst leer. */
  load: (api: DriveApi, scope: string) => Promise<DriveEntry[]>
  /** Was ein Eintrag hier erlaubt. Neue Bereiche ergänzen nur diese Tabelle. */
  capabilities: { browse: boolean; edit: boolean; restore: boolean }
}

/** Bereiche, deren Einträge Ordner zum Öffnen sind; geändert wird erst darin. */
const OPEN_ONLY = { browse: true, edit: false, restore: false }

export const SECTIONS: readonly Section[] = [
  {
    id: 'drive', title: 'Meine Ablage', icon: 'drive', route: ROUTES.drive,
    load: (api, folder) => api.listFolder(folder),
    capabilities: { browse: true, edit: true, restore: false },
  },
  {
    id: 'libraries', title: 'Bibliotheken', icon: 'libraries', route: ROUTES.libraries,
    load: (api) => api.listLibraries(), capabilities: OPEN_ONLY,
  },
  {
    id: 'shared', title: 'Geteilt', icon: 'shared', route: ROUTES.shared,
    load: (api) => api.listShared(), capabilities: OPEN_ONLY,
  },
  {
    id: 'recent', title: 'Zuletzt', icon: 'recent', route: ROUTES.recent,
    load: (api) => api.listRecent(),
    capabilities: { browse: false, edit: true, restore: false },
  },
  {
    id: 'favorites', title: 'Favoriten', icon: 'star', route: ROUTES.favorites,
    load: (api) => api.listFavorites(),
    capabilities: { browse: true, edit: true, restore: false },
  },
  {
    id: 'photos', title: 'Fotos', icon: 'image', route: ROUTES.photos,
    load: (api) => api.listPhotos(),
    capabilities: { browse: false, edit: true, restore: false },
  },
  {
    id: 'vault', title: 'Tresor', icon: 'vault', route: ROUTES.vault,
    // Eigene Seite (VaultPage): Inhalt ist Ende-zu-Ende verschlüsselt und liegt nicht unter /files.
    load: () => Promise.reject(new Error('Der Tresor hat eine eigene Seite')), capabilities: OPEN_ONLY,
  },
  {
    id: 'trash', title: 'Papierkorb', icon: 'trash', route: ROUTES.trash,
    load: async (api) => (await api.listTrash()).map(trashRow),
    capabilities: { browse: false, edit: false, restore: true },
  },
]

/** Suchergebnisse: kein Menüpunkt, erscheint, sobald etwas im Suchfeld steht. */
export const SEARCH_SECTION: Section = {
  id: 'search', title: 'Suchergebnisse', icon: 'search', route: ROUTES.drive,
  load: async (api, query) => {
    // Fällt die Inhaltssuche aus (Index kaputt, älterer Server), bleiben die Namenstreffer.
    const [names, contents] = await Promise.allSettled([api.search(query), api.searchContent(query)])
    if (names.status === 'rejected') throw names.reason
    const byName = names.value
    const byContent = contents.status === 'fulfilled' ? contents.value : []
    const snippets = new Map(byContent.map((e) => [e.path, e.snippet]))
    const named = new Set(byName.map((e) => e.path))
    return [...byName.map((e) => ({ ...e, snippet: snippets.get(e.path) })), ...byContent.filter((e) => !named.has(e.path))]
  },
  capabilities: { browse: true, edit: true, restore: false },
}

/**
 * Der Papierkorb kennt weder Grösse noch Änderungszeit. In der Liste steht in der
 * Datumsspalte deshalb der Zeitpunkt des Löschens; die id ist die des Papierkorbs.
 */
function trashRow(entry: TrashedEntry): DriveEntry {
  return { id: entry.id, name: entry.name, path: entry.path, isDir: entry.isDir, size: 0, modified: entry.deletedAt }
}

export function sectionById(id: SectionId): Section {
  const section = SECTIONS.find((s) => s.id === id)
  if (!section) throw new Error(`Unbekannter Bereich ${id}`)
  return section
}
