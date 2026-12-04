import { joinPath, parentOf } from '../../shared/lib/paths'
import type { DriveApi } from '../DriveApi'
import type { components } from '../schema.gen'
import { ACTIVITY_PAGE_SIZE, ApiError, isApiError, NetworkError, type Account, type ClientPlatform, type ClientRelease, type Activity, type DriveEntry, type EntryId, type FileVersion, type OutgoingShare, type TokenScope, type TrashedEntry, type UploadProgress } from '../types'
import { apiUrl, parseXhrError, requestJson } from './request'
import { TUS_FROM_BYTES, tusSupported, tusUpload } from './tus'

type WireEntry = components['schemas']['Entry']
type WireTrashEntry = components['schemas']['TrashEntry']
type WireContentHit = components['schemas']['ContentHit']
type WireSharedEntry = components['schemas']['SharedEntry']
/** Bibliothek und Tresor haben dieselbe Form: ein benannter Bereich mit eigenem Pfad. */
type WireArea = Pick<components['schemas']['Library'], 'id' | 'name' | 'path'>
type WirePhoto = components['schemas']['Photo']
type WireMe = components['schemas']['Me']
type WireShare = components['schemas']['Share']
type WireActivity = components['schemas']['Activity']
type WireVersion = components['schemas']['Version']

/** Typen, für die der Server Vorschaubilder erzeugt; bei anderen spart das den 404. */
/** Höchstwert des Servers für `limit` bei /photos. */
const PHOTO_PAGE_SIZE = 1000
const THUMBNAIL_TYPES = new Set(['image/jpeg', 'image/png', 'image/gif', 'image/webp'])

/** Spricht mit dem Rust-Server nach `docs/api/openapi.yaml`. */
export class HttpDriveApi implements DriveApi {
  async listFolder(path: string) {
    const entries = await requestJson<WireEntry[]>('GET', apiUrl('/files', { path }))
    return entries.map((e) => toEntry(e, path))
  }

  async listRecent() {
    return withPathOnly(await requestJson<WireEntry[]>('GET', apiUrl('/recent')))
  }

  async search(query: string) {
    return withPathOnly(await requestJson<WireEntry[]>('GET', apiUrl('/search', { q: query })))
  }

  async listPhotos() {
    const photos: DriveEntry[] = []
    // shortcut: lädt alle Seiten vor dem Anzeigen, bei vielen tausend Fotos spürbar; nachladen beim Scrollen, wenn es stört
    for (let offset = 0; ; offset += PHOTO_PAGE_SIZE) {
      const page = await requestJson<WirePhoto[]>('GET', apiUrl('/photos', { offset, limit: PHOTO_PAGE_SIZE }))
      photos.push(...page.filter((p) => p.entry.path !== undefined).map((p) => ({ ...toEntry(p.entry), takenOn: p.taken_on })))
      if (page.length < PHOTO_PAGE_SIZE) return photos
    }
  }

  async searchContent(query: string) {
    const hits = await requestJson<WireContentHit[]>('GET', apiUrl('/search/content', { q: query }))
    return hits.filter((hit) => hit.entry.path !== undefined).map((hit) => ({ ...toEntry(hit.entry), snippet: hit.snippet }))
  }

  async listTrash() {
    return (await requestJson<WireTrashEntry[]>('GET', apiUrl('/trash'))).map(toTrashed)
  }

  async me(): Promise<Account> {
    return toAccount(await requestJson<WireMe>('GET', apiUrl('/me')))
  }

  async setDisplayName(displayName: string) {
    return toAccount(await requestJson<WireMe>('PATCH', apiUrl('/me'), { display_name: displayName }))
  }

  async listLibraries() {
    return (await requestJson<WireArea[]>('GET', apiUrl('/libraries'))).map(toArea)
  }

  async listShared() {
    return withPathOnly(await requestJson<WireSharedEntry[]>('GET', apiUrl('/shared')))
  }

  async listFavorites() {
    return withPathOnly(await requestJson<WireEntry[]>('GET', apiUrl('/favorites')))
  }

  async setFavorite(entry: DriveEntry, on: boolean) {
    await requestJson(on ? 'PUT' : 'DELETE', apiUrl('/favorites', { path: entry.path }))
  }

  async listVault() {
    return (await requestJson<WireArea[]>('GET', apiUrl('/vaults'))).map(toArea)
  }

  async share(entry: DriveEntry, user: string, permission: TokenScope) {
    const { id } = await requestJson<{ id: string }>('POST', apiUrl('/shares'), { path: entry.path, user, permission })
    return id
  }

  async listShares(): Promise<OutgoingShare[]> {
    return (await requestJson<WireShare[]>('GET', apiUrl('/shares'))).map((wire) => ({
      id: wire.id,
      path: wire.path,
      userName: wire.user,
      permission: wire.permission,
      createdAt: wire.created_at,
    }))
  }

  async endShare(id: string) {
    await requestJson('DELETE', apiUrl(`/shares/${encodeURIComponent(id)}`))
  }

  async createFolder(parentPath: string, name: string) {
    const path = joinPath(parentPath, name)
    return toEntry(await requestJson<WireEntry>('POST', apiUrl('/folders'), { path }), parentPath)
  }

  async move(entry: DriveEntry, toPath: string) {
    const moved = await requestJson<WireEntry>('POST', apiUrl('/files/move'), { from: entry.path, to: toPath, if_match: entry.rev })
    return toEntry(moved, parentOf(toPath))
  }

  async moveToTrash(entry: DriveEntry) {
    const wire = await requestJson<WireTrashEntry | undefined>('DELETE', apiUrl('/files', { path: entry.path, if_match: entry.rev }))
    return wire ? toTrashed(wire) : null
  }

  async restore(trashId: EntryId) {
    return (await requestJson<{ path: string }>('POST', apiUrl(`/trash/${encodeURIComponent(trashId)}/restore`))).path
  }

  async upload(parentPath: string, file: File, onProgress?: (progress: UploadProgress) => void, ifMatch?: string, signal?: AbortSignal): Promise<DriveEntry> {
    // Über Cloudflare gehen höchstens 100 MB je Anfrage; Grösseres in Stücken, die nach Abbruch weiterlaufen.
    if (file.size > TUS_FROM_BYTES && (await tusSupported())) {
      return toEntry(await tusUpload(joinPath(parentPath, file.name), file, onProgress, ifMatch, signal), parentPath)
    }
    return this.putFile(parentPath, file, onProgress, ifMatch, signal)
  }

  private putFile(parentPath: string, file: File, onProgress?: (progress: UploadProgress) => void, ifMatch?: string, signal?: AbortSignal): Promise<DriveEntry> {
    const path = joinPath(parentPath, file.name)
    // XMLHttpRequest statt fetch, weil nur er Upload-Fortschritt meldet.
    return new Promise((resolve, reject) => {
      const xhr = new XMLHttpRequest()
      xhr.open('PUT', apiUrl('/files', { path, if_match: ifMatch }))
      xhr.setRequestHeader('Content-Type', 'application/octet-stream')
      xhr.upload.onprogress = (e) => onProgress?.({ loadedBytes: e.loaded, totalBytes: e.total || file.size })
      xhr.onerror = () => reject(new NetworkError())
      xhr.onabort = () => reject(new DOMException('Abgebrochen', 'AbortError'))
      signal?.addEventListener('abort', () => xhr.abort(), { once: true })
      if (signal?.aborted) return reject(new DOMException('Abgebrochen', 'AbortError'))
      xhr.onload = () => {
        if (xhr.status >= 400) return reject(parseXhrError(xhr))
        // Heute antwortet der Server mit 204 ohne Inhalt, geplant ist 200 mit dem neuen Stand.
        try {
          const wire: WireEntry = xhr.status === 204
            ? { name: file.name, path, is_dir: false, size: file.size, modified: Math.floor(Date.now() / 1000), mime: file.type || null }
            : JSON.parse(xhr.responseText)
          resolve(toEntry(wire, parentPath))
        } catch {
          reject(new ApiError('internal', 'Ungültige Antwort'))
        }
      }
      xhr.send(file)
    })
  }

  async listActivity(before?: number): Promise<Activity[]> {
    const wire = await requestJson<WireActivity[]>('GET', apiUrl('/activity', { before, limit: ACTIVITY_PAGE_SIZE }))
    return wire.map(toActivity)
  }

  async listVersions(entry: DriveEntry) {
    return (await requestJson<WireVersion[]>('GET', apiUrl('/versions', { path: entry.path }))).map(toVersion)
  }

  async labelVersion(id: number, label: string) {
    return toVersion(await requestJson<WireVersion>('PATCH', apiUrl(`/versions/${id}`), { label }))
  }

  async restoreVersion(id: number) {
    const wire = await requestJson<WireEntry>('POST', apiUrl(`/versions/${id}/restore`))
    return toEntry(wire)
  }

  thumbnailUrl(entry: DriveEntry, size: 256 | 1024): string | null {
    // Tresor-Inhalte sind verschlüsselt, der Server kann sie nicht verkleinern.
    if (entry.isDir || entry.vault || !THUMBNAIL_TYPES.has(entry.mime ?? '')) return null
    return apiUrl('/files/thumbnail', { path: entry.path, size, rev: entry.rev })
  }

  contentUrl(entry: DriveEntry): string {
    return apiUrl(entry.isDir ? '/files/zip' : '/files/content', { path: entry.path })
  }

  async latestClient(platform: ClientPlatform): Promise<ClientRelease | null> {
    try {
      const { version, size, url } = await requestJson<ClientRelease>('GET', apiUrl('/client/latest', { platform }))
      return { version, size, url }
    } catch (error) {
      if (isApiError(error, 'not_found')) return null
      throw error
    }
  }
}

export function toAccount(me: WireMe): Account {
  return { name: me.name, displayName: me.display_name ?? null, isAdmin: me.is_admin, usedBytes: me.used_bytes, quotaBytes: me.quota_bytes ?? null, maxUploadBytes: me.max_upload_bytes }
}

/** Ältere Server liefern `id` und `path` noch nicht; dann dient der Pfad als id. */
export function toEntry(wire: WireEntry, parentPath?: string): DriveEntry {
  const path = wire.path ?? joinPath(parentPath ?? '', wire.name)
  return {
    id: wire.id ?? path,
    name: wire.name,
    path,
    isDir: wire.is_dir,
    size: wire.size,
    modified: wire.modified,
    rev: wire.rev,
    mime: wire.mime ?? undefined,
    vault: wire.vault,
  }
}

/** Ein Bereich wird als Ordner gezeigt; Grösse und Änderungszeit kennt der Server dafür nicht. */
export function toArea(wire: WireArea): DriveEntry {
  return { id: wire.id, name: wire.name, path: wire.path, isDir: true, size: 0, modified: 0 }
}

/**
 * Ordnerübergreifende Listen brauchen den Pfad vom Server; ohne ihn liesse sich der Eintrag
 * nicht öffnen und eine Aktion träfe die Wurzel. Solche Einträge werden verworfen.
 */
function withPathOnly(entries: WireEntry[]): DriveEntry[] {
  return entries.filter((e) => e.path !== undefined).map((e) => toEntry(e))
}

function toVersion(wire: WireVersion): FileVersion {
  return { id: wire.id, size: wire.size, createdAt: wire.created_at, label: wire.label }
}

export function toTrashed(wire: WireTrashEntry): TrashedEntry {
  return {
    id: String(wire.id),
    name: wire.path.split('/').pop() ?? wire.path,
    path: wire.path,
    isDir: wire.is_dir,
    deletedAt: wire.deleted_at,
  }
}

export function toActivity({ id, at, user, via, action, path, to }: WireActivity): Activity {
  return { id, at, user, via, action, path, to }
}
