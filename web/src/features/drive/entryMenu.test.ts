import { describe, expect, it, vi } from 'vitest'
import type { DriveEntry } from '../../api/types'
import { entryMenu, type EntryCommands } from './entryMenu'
import { sectionById } from './sections'

const commands: EntryCommands = { open: vi.fn(), download: vi.fn(), rename: vi.fn(), move: vi.fn(), share: vi.fn(), trash: vi.fn(), restore: vi.fn(), versions: vi.fn(), favorite: vi.fn() }
const entry = (path: string, vault = false): DriveEntry => ({ id: path, name: path, path, isDir: false, size: 1, modified: 0, vault })
const labels = (e: DriveEntry) => entryMenu(sectionById('drive'), e, commands).flatMap((i) => (i === 'separator' ? [] : [i.label]))

describe('entryMenu', () => {
  it('adds to favorites everywhere and removes only in the favorites list', () => {
    expect(labels(entry('Notizen.txt'))).toContain('Zu Favoriten')
    const inFavorites = entryMenu(sectionById('favorites'), entry('Notizen.txt'), commands).flatMap((i) => (i === 'separator' ? [] : [i.label]))
    expect(inFavorites).toContain('Aus Favoriten entfernen')
    expect(inFavorites).not.toContain('Zu Favoriten')
  })

  it('offers sharing only for own entries', () => {
    expect(labels(entry('Notizen.txt'))).toContain('Teilen')
    expect(labels(entry('@Familie/Foto.jpg'))).not.toContain('Teilen')
    expect(labels(entry('~mia/Plan.pdf'))).not.toContain('Teilen')
    expect(labels(entry('Geheim.txt', true))).not.toContain('Teilen')
  })

  it('offers turning own folders into a library only to admins', () => {
    const folder = (path: string, vault = false): DriveEntry => ({ ...entry(path, vault), isDir: true })
    const admin = { ...commands, toLibrary: vi.fn() }
    const adminLabels = (e: DriveEntry) => entryMenu(sectionById('drive'), e, admin).flatMap((i) => (i === 'separator' ? [] : [i.label]))
    expect(adminLabels(folder('Belege'))).toContain('In Bibliothek umwandeln')
    expect(adminLabels(entry('Notizen.txt'))).not.toContain('In Bibliothek umwandeln')
    expect(adminLabels(folder('@Familie/Fotos'))).not.toContain('In Bibliothek umwandeln')
    expect(adminLabels(folder('Geheim', true))).not.toContain('In Bibliothek umwandeln')
    expect(labels(folder('Belege'))).not.toContain('In Bibliothek umwandeln')
  })

  it('offers downloading folders too', () => {
    expect(labels({ ...entry('Belege'), isDir: true })).toEqual(['Öffnen', 'Herunterladen', 'Zu Favoriten', 'Teilen', 'Umbenennen', 'Verschieben', 'In den Papierkorb'])
  })
})
