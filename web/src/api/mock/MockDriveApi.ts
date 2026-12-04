import { freeName, isValidName, joinPath, parentOf } from '../../shared/lib/paths'
import type { DriveApi } from '../DriveApi'
import { ACTIVITY_PAGE_SIZE, ApiError, type Activity, type ClientPlatform, type ClientRelease, type DriveEntry, type EntryId, type FileVersion, type OutgoingShare, type TokenScope, type TrashedEntry, type UploadProgress } from '../types'
import { ACCOUNT_FIXTURE, activityFixture, driveFixture, libraryFixture, sharedFixture } from './fixtures'

export interface MockOptions {
  /** Künstliche Antwortzeit in ms, damit Ladezustände sichtbar werden. In Tests 0. */
  latencyMs?: number
  now?: () => number
}

interface TrashRecord {
  entry: TrashedEntry
  original: DriveEntry
  /** Mit gelöschte Unterelemente eines Ordners, damit Wiederherstellen sie zurückbringt. */
  descendants: DriveEntry[]
}

const LIST_LIMIT = 50
const UPLOAD_STEPS = 8
const MOCK_USERS = ['Mia', 'Jonas']

/** Hält Daten im Speicher und verhält sich wie im API-Vertrag beschrieben, inklusive Fehlercodes. */
export class MockDriveApi implements DriveApi {
  private readonly entries = new Map<EntryId, DriveEntry>()
  private readonly trash = new Map<EntryId, TrashRecord>()
  private readonly latencyMs: number
  private readonly now: () => number
  private nextId = 1

  constructor(options: MockOptions = {}) {
    this.latencyMs = options.latencyMs ?? 0
    this.now = options.now ?? (() => Math.floor(Date.now() / 1000))
    for (const entry of driveFixture(this.now())) this.entries.set(entry.id, entry)
    for (const entry of libraryFixture(this.now())) this.entries.set(entry.id, entry)
    for (const entry of sharedFixture(this.now())) this.entries.set(entry.id, entry)
    this.activity = activityFixture(this.now())
    const notes = this.findByPath('Notizen.txt')
    if (notes) this.versions.set(notes.id, [{ id: this.nextVersionId++, size: 3 * 1024, createdAt: notes.modified - 3600, label: null }])
  }

  listFolder(path: string) {
    return this.respond(() => {
      if (path !== '' && !this.findByPath(path)?.isDir) throw new ApiError('not_found', `Ordner ${path} fehlt`)
      return sortForDisplay(this.childrenOf(path))
    })
  }

  listRecent() {
    return this.respond(() =>
      [...this.entries.values()]
        .filter((e) => !e.isDir)
        .sort((a, b) => b.modified - a.modified)
        .slice(0, LIST_LIMIT),
    )
  }

  search(query: string) {
    return this.respond(() => {
      const needle = query.trim().toLowerCase()
      if (!needle) throw new ApiError('invalid_input', 'Suchbegriff fehlt')
      return sortForDisplay([...this.entries.values()].filter((e) => e.name.toLowerCase().includes(needle))).slice(
        0,
        LIST_LIMIT,
      )
    })
  }

  listPhotos() {
    return this.respond(() =>
      [...this.entries.values()]
        // Wie der Server: nur die eigene Ablage, ohne Bibliotheken (@) und Geteiltes (~).
        .filter((e) => e.mime?.startsWith('image/') && !/^[@~]/.test(e.path))
        .map((e) => ({ ...e, takenOn: new Date(e.modified * 1000).toISOString().slice(0, 10) }))
        .sort((a, b) => b.takenOn.localeCompare(a.takenOn)),
    )
  }

  /** Der Mock-Inhalt jeder Datei ist `Mock-Inhalt von <Pfad>`, siehe `contentUrl`. */
  searchContent(query: string) {
    return this.respond(() => {
      const needle = query.trim().toLowerCase()
      if (!needle) throw new ApiError('invalid_input', 'Suchbegriff fehlt')
      return [...this.entries.values()]
        .filter((e) => !e.isDir && e.path.toLowerCase().includes(needle))
        .slice(0, LIST_LIMIT)
        .map((e) => {
          const at = e.path.toLowerCase().indexOf(needle)
          return { ...e, snippet: `Mock-Inhalt von ${e.path.slice(0, at)}«${e.path.slice(at, at + needle.length)}»${e.path.slice(at + needle.length)}` }
        })
    })
  }

  listTrash() {
    return this.respond(() => [...this.trash.values()].map((r) => r.entry).sort((a, b) => b.deletedAt - a.deletedAt))
  }

  /** Wird von `MockAuthApi` umgeschaltet; abgemeldet antwortet `me` wie der Server mit `unauthorized`. */
  signedIn = true

  me() {
    return this.respond(() => {
      if (!this.signedIn) throw new ApiError('unauthorized', 'Nicht angemeldet')
      return { ...ACCOUNT_FIXTURE, displayName: this.displayName }
    })
  }

  private displayName: string | null = null

  /** Wie der Server: getrimmt, leer entfernt, höchstens 60 Zeichen. */
  setDisplayName(displayName: string) {
    return this.respond(() => {
      const trimmed = displayName.trim()
      if ([...trimmed].length > 60) throw new ApiError('invalid_input', 'Anzeigename ungültig')
      this.displayName = trimmed || null
      return { ...ACCOUNT_FIXTURE, displayName: this.displayName }
    })
  }

  listLibraries() {
    return this.respond(() => [...this.entries.values()].filter((e) => isLibrary(e.path)))
  }

  /** Mit mir Geteiltes liegt wie im Vertrag unter `~<Besitzer>/<Name>`. */
  listShared() {
    return this.respond(() => sortForDisplay([...this.entries.values()].filter((e) => /^~[^/]+\/[^/]+$/.test(e.path))))
  }

  /** Ids in Reihenfolge des Hinzufügens; Gelöschtes fehlt in der Liste, bleibt aber gemerkt. */
  private readonly favorites = new Set<EntryId>()

  listFavorites() {
    return this.respond(() => [...this.favorites].reverse().flatMap((id) => this.entries.get(id) ?? []))
  }

  setFavorite(entry: DriveEntry, on: boolean) {
    return this.respond(() => {
      if (!on) return void this.favorites.delete(entry.id)
      // Wirft not_found wie der Server; erneutes Hinzufügen rückt nach vorn.
      const id = this.current(entry).id
      this.favorites.delete(id)
      this.favorites.add(id)
    })
  }

  listVault() {
    return this.respond((): DriveEntry[] => [])
  }

  /** Freigaben im Mock; „Mia“ und „Jonas“ gibt es, alle anderen Namen nicht. */
  readonly shares: OutgoingShare[] = []

  share(entry: DriveEntry, user: string, permission: TokenScope) {
    return this.respond(() => {
      const current = this.current(entry)
      if (current.vault) throw new ApiError('vault_locked', 'Tresor nicht teilbar')
      if (!MOCK_USERS.includes(user.trim())) throw new ApiError('not_found', `Nutzer ${user} fehlt`)
      const id = `s${this.nextId++}`
      this.shares.push({ id, path: current.path, userName: user.trim(), permission, createdAt: this.now() })
      return id
    })
  }

  listShares() {
    return this.respond(() => [...this.shares])
  }

  endShare(id: string) {
    return this.respond(() => {
      const index = this.shares.findIndex((s) => s.id === id)
      if (index < 0) throw new ApiError('not_found', 'Freigabe fehlt')
      this.shares.splice(index, 1)
    })
  }

  createFolder(parentPath: string, name: string) {
    return this.respond(() => this.insert(parentPath, name.trim(), { isDir: true, size: 0 }))
  }

  move(entry: DriveEntry, toPath: string) {
    return this.respond(() => {
      const current = this.current(entry)
      const parent = parentOf(toPath)
      const name = toPath.slice(parent ? parent.length + 1 : 0)
      if (parent !== '' && !this.findByPath(parent)?.isDir) throw new ApiError('not_found', 'Zielordner fehlt')
      this.assertFreeName(parent, name, current.id)
      const moved = { ...current, name, path: toPath, rev: this.newRev(), modified: this.now() }
      this.entries.set(current.id, moved)
      if (current.isDir) this.movePrefix(current.path, toPath)
      return moved
    })
  }

  /** Wie der Server bei POST /admin/libraries mit `from`: nur ein eigener Ordner, Inhalt wandert nach `@<name>`. */
  convertToLibrary(from: string, name: string) {
    return this.respond(() => {
      if (from === '' || /^[@~]/.test(from)) throw new ApiError('invalid_input', 'Kein eigener Ordner')
      const folder = this.findByPath(from)
      if (!folder) throw new ApiError('not_found', 'Ordner fehlt')
      if (!folder.isDir || folder.vault) throw new ApiError('invalid_input', 'Kein eigener Ordner')
      if (this.findByPath(`@${name}`)) throw new ApiError('conflict', 'Name vergeben')
      this.entries.set(folder.id, { ...folder, name, path: `@${name}`, rev: this.newRev() })
      this.movePrefix(from, `@${name}`)
    })
  }

  moveToTrash(entry: DriveEntry) {
    return this.respond((): TrashedEntry | null => {
      const current = this.current(entry)
      const descendants = current.isDir ? this.descendantsOf(current.path) : []
      for (const d of [current, ...descendants]) this.entries.delete(d.id)
      // Wie der Server: in fremder Ablage landet es im Papierkorb des Besitzers, nicht in meinem.
      if (/^[~@]/.test(current.path)) return null
      const trashed: TrashedEntry = {
        id: `t${this.nextId++}`,
        name: current.name,
        path: current.path,
        isDir: current.isDir,
        deletedAt: this.now(),
      }
      this.trash.set(trashed.id, { entry: trashed, original: current, descendants })
      return trashed
    })
  }

  restore(trashId: EntryId) {
    return this.respond(() => {
      const record = this.trash.get(trashId)
      if (!record) throw new ApiError('not_found', 'Nicht im Papierkorb')
      const { original, descendants } = record
      const wanted = parentOf(original.path)
      const parent = wanted === '' || this.findByPath(wanted)?.isDir ? wanted : ''
      const name = freeName(original.name, (candidate) => this.nameTaken(parent, candidate))
      const restored = { ...original, name, path: joinPath(parent, name), rev: this.newRev() }
      this.trash.delete(trashId)
      this.entries.set(restored.id, restored)
      for (const d of descendants) this.entries.set(d.id, { ...d, path: restored.path + d.path.slice(original.path.length) })
      return restored.path
    })
  }

  async upload(parentPath: string, file: File, onProgress?: (progress: UploadProgress) => void, ifMatch?: string, signal?: AbortSignal) {
    for (let step = 1; step <= UPLOAD_STEPS; step++) {
      await this.delay(this.latencyMs)
      signal?.throwIfAborted()
      onProgress?.({ loadedBytes: Math.round((file.size * step) / UPLOAD_STEPS), totalBytes: file.size })
    }
    const existing = this.childrenOf(parentPath).find((e) => e.name === file.name && !e.isDir)
    if (existing) {
      // Wie der Server: nur mit passender rev überschreiben, die alte Fassung wird zur Version.
      if (ifMatch === undefined) throw new ApiError('conflict', 'Datei existiert')
      if (ifMatch !== existing.rev) throw new ApiError('precondition_failed', 'Datei wurde geändert')
      this.keepVersion(existing)
      const replaced = { ...existing, size: file.size, modified: this.now(), rev: this.newRev(), mime: file.type || existing.mime }
      this.entries.set(existing.id, replaced)
      return replaced
    }
    return this.insert(parentPath, file.name, { isDir: false, size: file.size, mime: file.type || undefined })
  }

  /** Neueste zuerst; Tests können Einträge anhängen. */
  readonly activity: Activity[]

  listActivity(before?: number) {
    return this.respond(() => this.activity.filter((a) => before === undefined || a.id < before).slice(0, ACTIVITY_PAGE_SIZE))
  }

  /** Frühere Fassungen je Eintrag, neueste zuerst. */
  private readonly versions = new Map<EntryId, FileVersion[]>()
  private nextVersionId = 1

  private keepVersion(entry: DriveEntry) {
    const version = { id: this.nextVersionId++, size: entry.size, createdAt: entry.modified, label: null }
    this.versions.set(entry.id, [version, ...(this.versions.get(entry.id) ?? [])])
  }

  private findVersion(id: number): { entryId: EntryId; version: FileVersion } {
    for (const [entryId, list] of this.versions) {
      const version = list.find((v) => v.id === id)
      if (version) return { entryId, version }
    }
    throw new ApiError('not_found', 'Version fehlt')
  }

  listVersions(entry: DriveEntry) {
    return this.respond(() => [...(this.versions.get(this.current(entry).id) ?? [])])
  }

  /** Wie der Server: leer entfernt den Namen, höchstens 200 Zeichen. */
  labelVersion(id: number, label: string) {
    return this.respond(() => {
      if ([...label].length > 200) throw new ApiError('invalid_input', 'Name zu lang')
      const { version } = this.findVersion(id)
      version.label = label || null
      return { ...version }
    })
  }

  restoreVersion(id: number) {
    return this.respond(() => {
      const { entryId, version } = this.findVersion(id)
      const entry = this.entries.get(entryId)
      if (!entry) throw new ApiError('not_found', 'Datei fehlt')
      this.versions.set(entryId, (this.versions.get(entryId) ?? []).filter((v) => v.id !== id))
      this.keepVersion(entry)
      const restored = { ...entry, size: version.size, modified: this.now(), rev: this.newRev() }
      this.entries.set(entryId, restored)
      return restored
    })
  }

  /** Bilder als farbige Fläche, damit Kacheln im Mock zeigen, wo ein Vorschaubild sitzt. */
  thumbnailUrl(entry: DriveEntry) {
    if (!entry.mime?.startsWith('image/')) return null
    return `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="4" height="3"><rect width="4" height="3" fill="#7aa2e3"/></svg>')}`
  }

  /** Liefert einen echten, herunterladbaren Platzhalter-Inhalt, damit „Herunterladen“ eine Datei erzeugt. */
  contentUrl(entry: DriveEntry): string {
    const content = new Blob([`Mock-Inhalt von ${entry.path}\n`], { type: entry.mime ?? 'text/plain' })
    return URL.createObjectURL(content)
  }

  /** Wie heute auf dem Pi: nur für Windows liegt ein Release, für den Mac noch nicht. */
  latestClient(platform: ClientPlatform) {
    return this.respond((): ClientRelease | null =>
      platform === 'windows-x86_64' ? { version: '0.4.0', size: 9_400_000, url: '/api/client/download/DriveReloaded-Setup-0.4.0.exe' } : null,
    )
  }

  private insert(parentPath: string, name: string, fields: Pick<DriveEntry, 'isDir' | 'size' | 'mime'>): DriveEntry {
    if (parentPath !== '' && !this.findByPath(parentPath)?.isDir) throw new ApiError('not_found', 'Zielordner fehlt')
    this.assertFreeName(parentPath, name)
    const entry: DriveEntry = {
      id: `m${this.nextId++}`,
      name,
      path: joinPath(parentPath, name),
      modified: this.now(),
      rev: this.newRev(),
      ...fields,
    }
    this.entries.set(entry.id, entry)
    return entry
  }

  /** Prüft wie `if_match`, dass der Client den aktuellen Stand kennt. */
  private current(entry: DriveEntry): DriveEntry {
    const stored = this.entries.get(entry.id)
    if (!stored) throw new ApiError('not_found', 'Eintrag fehlt')
    if (entry.rev && entry.rev !== stored.rev) throw new ApiError('precondition_failed', 'Eintrag wurde inzwischen geändert')
    return stored
  }

  private assertFreeName(parentPath: string, name: string, ignoreId?: EntryId): void {
    if (!isValidName(name)) throw new ApiError('invalid_input', 'Ungültiger Name')
    if (this.nameTaken(parentPath, name, ignoreId)) throw new ApiError('conflict', 'Name bereits vorhanden')
  }

  private nameTaken(parentPath: string, name: string, ignoreId?: EntryId): boolean {
    return this.childrenOf(parentPath).some((e) => e.id !== ignoreId && e.name.toLowerCase() === name.toLowerCase())
  }

  private findByPath(path: string): DriveEntry | undefined {
    return [...this.entries.values()].find((e) => e.path === path)
  }

  private childrenOf(path: string): DriveEntry[] {
    // Bibliotheken hängen nicht in der eigenen Ablage, auch wenn ihr Pfad keinen Elternordner hat.
    return [...this.entries.values()].filter((e) => parentOf(e.path) === path && !(path === '' && isLibrary(e.path)))
  }

  private descendantsOf(path: string): DriveEntry[] {
    return [...this.entries.values()].filter((e) => e.path.startsWith(`${path}/`))
  }

  private movePrefix(from: string, to: string): void {
    for (const d of this.descendantsOf(from)) this.entries.set(d.id, { ...d, path: to + d.path.slice(from.length) })
  }

  private newRev(): string {
    return `r${this.nextId++}`
  }

  private async respond<T>(produce: () => T): Promise<T> {
    await this.delay(this.latencyMs)
    return produce()
  }

  private delay(ms: number): Promise<void> {
    return ms > 0 ? new Promise((resolve) => setTimeout(resolve, ms)) : Promise.resolve()
  }
}

/** Ordner zuerst, dann nach Name, wie der Server sortiert. */
function sortForDisplay(entries: DriveEntry[]): DriveEntry[] {
  return [...entries].sort(
    (a, b) => Number(b.isDir) - Number(a.isDir) || a.name.localeCompare(b.name, 'de', { sensitivity: 'base' }),
  )
}

function isLibrary(path: string): boolean {
  return path.startsWith('@') && !path.includes('/')
}
