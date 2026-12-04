import type { Account, Activity, ClientPlatform, ClientRelease, DriveEntry, EntryId, FileVersion, OutgoingShare, TokenScope, TrashedEntry, UploadProgress } from './types'

/**
 * Alles, was die Nutzerseite vom Server braucht. Die Oberfläche kennt nur diese
 * Schnittstelle; ob dahinter Mock-Daten oder der Rust-Server stehen, entscheidet `createApi`.
 * Die Methoden folgen den Endpunkten in `docs/api/openapi.yaml`.
 */
export interface DriveApi {
  /** GET /files */
  listFolder(path: string): Promise<DriveEntry[]>
  /** GET /recent */
  listRecent(): Promise<DriveEntry[]>
  /** GET /search */
  search(query: string): Promise<DriveEntry[]>
  /** GET /photos, alle Seiten, neueste Aufnahme zuerst */
  listPhotos(): Promise<DriveEntry[]>
  /** GET /search/content, beste zuerst, jeweils mit `snippet` */
  searchContent(query: string): Promise<DriveEntry[]>
  /** GET /trash */
  listTrash(): Promise<TrashedEntry[]>
  /** GET /me */
  me(): Promise<Account>
  /** PATCH /me; leer entfernt den Anzeigenamen */
  setDisplayName(displayName: string): Promise<Account>

  /** GET /libraries, je Bibliothek ein Ordner mit Pfad `@<Name>` */
  listLibraries(): Promise<DriveEntry[]>
  /** GET /shared, Pfade im Namensraum `~<Besitzer>/<Name>` */
  listShared(): Promise<DriveEntry[]>
  /** GET /favorites, zuletzt hinzugefügte zuerst */
  listFavorites(): Promise<DriveEntry[]>
  /** PUT bzw. DELETE /favorites; beides ist auch doppelt kein Fehler */
  setFavorite(entry: DriveEntry, on: boolean): Promise<void>
  /** GET /vaults, je Tresor ein Ordner */
  listVault(): Promise<DriveEntry[]>

  /** POST /folders */
  createFolder(parentPath: string, name: string): Promise<DriveEntry>
  /** POST /files/move, auch für Umbenennen */
  move(entry: DriveEntry, toPath: string): Promise<DriveEntry>
  /** DELETE /files; `null` in fremder Ablage (`~…`, `@…`), dort gibt es für mich nichts wiederherzustellen. */
  moveToTrash(entry: DriveEntry): Promise<TrashedEntry | null>
  /** POST /trash/{id}/restore, liefert den Pfad nach dem Wiederherstellen */
  restore(trashId: EntryId): Promise<string>
  /** PUT /files; ohne `ifMatch` nur Neuanlage, mit der rev der vorhandenen Datei Überschreiben */
  upload(parentPath: string, file: File, onProgress?: (progress: UploadProgress) => void, ifMatch?: string, signal?: AbortSignal): Promise<DriveEntry>
  /** POST /shares mit dem Nutzernamen; liefert die id der Freigabe */
  share(entry: DriveEntry, user: string, permission: TokenScope): Promise<string>
  /** GET /shares, eigene ausgehende Freigaben */
  listShares(): Promise<OutgoingShare[]>
  /** DELETE /shares/{id} */
  endShare(id: string): Promise<void>
  /** GET /activity, neueste zuerst; `before` ist die id des letzten Eintrags der vorigen Seite */
  listActivity(before?: number): Promise<Activity[]>
  /** GET /versions, neueste zuerst */
  listVersions(entry: DriveEntry): Promise<FileVersion[]>
  /** PATCH /versions/{id}; leer entfernt den Namen */
  labelVersion(id: number, label: string): Promise<FileVersion>
  /** POST /versions/{id}/restore; die jetzige Fassung wird selbst Version */
  restoreVersion(id: number): Promise<DriveEntry>
  /** GET /files/thumbnail als Bildadresse; `null`, wenn der Server für diesen Typ keins erzeugt */
  thumbnailUrl(entry: DriveEntry, size: 256 | 1024): string | null
  /** GET /files/content, bei Ordnern /files/zip; taugt direkt als Download-Link */
  contentUrl(entry: DriveEntry): string
  /** GET /client/latest; `null`, solange für die Plattform kein Release liegt (404) */
  latestClient(platform: ClientPlatform): Promise<ClientRelease | null>
}
