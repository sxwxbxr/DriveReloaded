import type { VaultApi } from '../api/VaultApi'
import { ApiError, isApiError, type DriveEntry } from '../api/types'
import { joinPath, parentOf } from '../shared/lib/paths'
import type { VaultCrypto } from './crypto'
import type { VaultKey } from './wasm/vault.js'

/** Klartext-Verzeichnis nach vault-crypto (`Directory`); unbekannte Felder bleiben erhalten. */
export interface VaultDirectory {
  version: number
  folders: string[]
  files: VaultFile[]
  [field: string]: unknown
}

export interface VaultFile {
  path: string
  blob: string
  size: number
  /** Millisekunden seit 1970. */
  modified: number
  blake3: string
  header: string
  [field: string]: unknown
}

const EMPTY: VaultDirectory = { version: 1, folders: [], files: [] }
/** Browser und Sync-Client schreiben dasselbe Verzeichnis; nach so vielen 412 in Folge aufgeben. */
const MAX_ATTEMPTS = 3
/** Eine Anfrage darf durch Cloudflare höchstens 100 MB gross sein; dazu kommen Kopf und Tags. */
export const MAX_VAULT_FILE_BYTES = 95 * 1024 * 1024

/** Dateien im Tresor: alles wird hier ver- und entschlüsselt, der Server sieht nur Blobs. */
export class VaultFiles {
  private readonly api: VaultApi
  private readonly crypto: VaultCrypto
  private readonly vaultId: string
  private readonly key: VaultKey

  constructor(api: VaultApi, crypto: VaultCrypto, vaultId: string, key: VaultKey) {
    this.api = api
    this.crypto = crypto
    this.vaultId = vaultId
    this.key = key
  }

  async load(): Promise<{ directory: VaultDirectory; rev: string | null }> {
    const sealed = await this.api.getDirectory(this.vaultId)
    if (!sealed) return { directory: structuredClone(EMPTY), rev: null }
    return { directory: JSON.parse(this.crypto.openDirectory(this.key, sealed.data)) as VaultDirectory, rev: sealed.rev }
  }

  /**
   * Ändert das Verzeichnis über den aktuellen Stand. War jemand schneller (412, oder 409 beim
   * allerersten Verzeichnis), wird neu geladen und `change` auf den neuen Stand angewandt.
   */
  async update(change: (directory: VaultDirectory) => VaultDirectory): Promise<VaultDirectory> {
    for (let attempt = 1; ; attempt++) {
      const { directory, rev } = await this.load()
      const next = change(directory)
      try {
        await this.api.putDirectory(this.vaultId, this.crypto.sealDirectory(this.key, JSON.stringify(next)), rev ?? undefined)
        return next
      } catch (error) {
        const raced = isApiError(error, 'precondition_failed') || (rev === null && isApiError(error, 'conflict'))
        if (!raced || attempt === MAX_ATTEMPTS) throw error
      }
    }
  }

  /** Gleicher Pfad ersetzt die Datei; der alte Blob geht in den Tresor-Papierkorb (30 Tage). */
  async upload(folder: string, file: File): Promise<VaultDirectory> {
    // shortcut: ganze Datei im Speicher und in einer Anfrage; Stückweise über tus (vault/blob), sobald grössere Dateien in den Tresor sollen
    if (file.size > MAX_VAULT_FILE_BYTES) throw new VaultFileTooLargeError(file.name)
    const plain = new Uint8Array(await file.arrayBuffer())
    const sealed = this.crypto.encryptFile(this.key, plain)
    const entry: VaultFile = {
      path: joinPath(folder, file.name.normalize('NFC')),
      blob: newBlobId(),
      size: plain.length,
      modified: file.lastModified,
      blake3: this.crypto.blake3Hex(plain),
      header: this.crypto.headerDigest(sealed),
    }
    // Scheitert das Verzeichnis danach, bleibt der Blob verwaist; Clients räumen solche nach 24 h auf (Vertrag).
    await this.api.putBlob(this.vaultId, entry.blob, sealed)
    let replaced: VaultFile | undefined
    const directory = await this.update((d) => {
      replaced = d.files.find((f) => f.path === entry.path)
      return { ...d, files: [...d.files.filter((f) => f.path !== entry.path), entry] }
    })
    if (replaced) await this.trashBlobs([replaced.blob])
    return directory
  }

  /** Entschlüsselt eine Datei; ein Blob, der nicht zum Eintrag gehört, wird abgelehnt. */
  async download(file: VaultFile): Promise<Uint8Array> {
    const sealed = await this.api.getBlob(this.vaultId, file.blob)
    if (sealed.length < this.crypto.headerLen() || this.crypto.headerDigest(sealed) !== file.header) {
      throw new VaultMismatchError()
    }
    const plain = this.crypto.decryptFile(this.key, sealed)
    // Wie der Sync-Client: auch der Inhalt muss zum Eintrag passen.
    if (this.crypto.blake3Hex(plain) !== file.blake3) throw new VaultMismatchError()
    return plain
  }

  createFolder(path: string): Promise<VaultDirectory> {
    return this.update((d) => (d.folders.includes(path) ? d : { ...d, folders: [...d.folders, path] }))
  }

  /** Löscht Dateien und Ordner samt Inhalt; ihre Blobs gehen in den Tresor-Papierkorb. */
  async remove(paths: string[]): Promise<VaultDirectory> {
    const inside = (path: string) => paths.some((p) => path === p || path.startsWith(`${p}/`))
    let removed: VaultFile[] = []
    const directory = await this.update((d) => {
      removed = d.files.filter((f) => inside(f.path))
      return { ...d, folders: d.folders.filter((f) => !inside(f)), files: d.files.filter((f) => !inside(f.path)) }
    })
    await this.trashBlobs(removed.map((f) => f.blob))
    return directory
  }

  /**
   * Holt einen früheren Verzeichnisstand zurück; das ergibt einen neuen Stand, rückgängig geht
   * also wieder über die Stände. Blobs, die seither gelöscht wurden, kommen aus dem Papierkorb.
   */
  /** Schreibt einen früheren Stand als neuen Stand. Dateien, deren Blob endgültig weg ist, fallen weg und kommen als `missing` zurück. */
  async restoreVersion(rev: string): Promise<{ directory: VaultDirectory; missing: string[] }> {
    const old = await this.api.getDirectory(this.vaultId, rev)
    if (!old) throw new ApiError('not_found', 'Stand fehlt')
    const directory = JSON.parse(this.crypto.openDirectory(this.key, old.data)) as VaultDirectory
    const stored = new Set((await this.api.listBlobs(this.vaultId)).map((b) => b.id))
    const trashed = new Set((await this.api.listTrash(this.vaultId)).map((b) => b.id))
    const missing = directory.files.filter((f) => !stored.has(f.blob) && !trashed.has(f.blob)).map((f) => f.path)
    for (const file of directory.files) {
      if (trashed.has(file.blob)) await this.api.restoreBlob(this.vaultId, file.blob)
    }
    const kept = { ...directory, files: directory.files.filter((f) => !missing.includes(f.path)) }
    return { directory: await this.update(() => kept), missing }
  }

  private async trashBlobs(blobs: string[]) {
    for (const blob of blobs) {
      await this.api.deleteBlob(this.vaultId, blob).catch((error: unknown) => {
        // Schon weg (anderes Gerät): Ziel erreicht.
        if (!isApiError(error, 'not_found')) throw error
      })
    }
  }
}

/** Der Server lieferte einen Blob, der nicht zum Verzeichniseintrag passt (vertauscht oder alt). */
export class VaultMismatchError extends Error {
  constructor() {
    super('Datei passt nicht zum Verzeichnis')
    this.name = 'VaultMismatchError'
  }
}

export class VaultFileTooLargeError extends Error {
  constructor(name: string) {
    super(`„${name}“ ist grösser als 95 MB und passt noch nicht in den Tresor`)
    this.name = 'VaultFileTooLargeError'
  }
}

/** 16 Zufallsbytes als base64url, 22 Zeichen, passt zu `^[A-Za-z0-9_-]{16,64}$`. */
export function newBlobId(): string {
  let binary = ''
  for (const byte of crypto.getRandomValues(new Uint8Array(16))) binary += String.fromCharCode(byte)
  return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}

/** Direkte Kinder von `folder` für die Dateiliste; Ordner entstehen auch aus Dateipfaden. */
export function childrenOf(directory: VaultDirectory, folder: string): DriveEntry[] {
  const prefix = folder === '' ? '' : `${folder}/`
  const folders = new Set<string>()
  for (const path of [...directory.folders, ...directory.files.map((f) => f.path)]) {
    if (!path.startsWith(prefix)) continue
    const first = path.slice(prefix.length).split('/')[0]!
    if (path.slice(prefix.length).includes('/') || directory.folders.includes(path)) folders.add(joinPath(folder, first))
  }
  const dirs = [...folders].map((path) => ({ id: `d:${path}`, name: path.slice(prefix.length), path, isDir: true, size: 0, modified: 0, vault: true }))
  const files = directory.files
    .filter((f) => parentOf(f.path) === folder)
    .map((f) => ({ id: `f:${f.path}`, name: f.path.slice(prefix.length), path: f.path, isDir: false, size: f.size, modified: Math.floor(f.modified / 1000), vault: true }))
  const byName = (a: DriveEntry, b: DriveEntry) => a.name.localeCompare(b.name, 'de')
  return [...dirs.sort(byName), ...files.sort(byName)]
}
