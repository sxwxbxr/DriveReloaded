import { ApiError } from '../types'
import type { NewVaultWrapping, Vault, VaultApi, VaultBlob, VaultWrapping } from '../VaultApi'

const BLOB_ID = /^[A-Za-z0-9_-]{16,64}$/
const MAX_WRAPPINGS = 16

interface MockVault {
  vault: Omit<Vault, 'directoryRev' | 'usedBytes' | 'blobs' | 'trashBytes'>
  wrappings: VaultWrapping[]
  /** Neuster Stand zuletzt. */
  directory: { rev: string; data: Uint8Array; createdAt: number }[]
  blobs: Map<string, { data: Uint8Array; createdAt: number }>
  trash: Map<string, { data: Uint8Array; createdAt: number }>
}

/** Tresor-Speicher im Speicher, mit den Regeln aus Vertrag S11 (if_match, Unveränderlichkeit, letzte Hülle). */
export class MockVaultApi implements VaultApi {
  private readonly vaults = new Map<string, MockVault>()
  private nextId = 1
  private readonly latencyMs: number
  private readonly now: () => number

  constructor(options: { latencyMs?: number; now?: () => number } = {}) {
    this.latencyMs = options.latencyMs ?? 0
    this.now = options.now ?? (() => Math.floor(Date.now() / 1000))
  }

  listVaults() {
    return this.respond(() => [...this.vaults.values()].map((v) => this.summary(v)))
  }

  createVault(name: string, wrappings: NewVaultWrapping[]) {
    return this.respond(() => {
      if (name.length < 1 || name.length > 64 || wrappings.length < 1 || wrappings.length > MAX_WRAPPINGS) {
        throw new ApiError('invalid_input', 'Name oder Hüllen ungültig')
      }
      if ([...this.vaults.values()].some((v) => v.vault.name === name)) throw new ApiError('conflict', 'Name vergeben')
      const id = `v${this.nextId++}`
      const vault: MockVault = { vault: { id, name, createdAt: this.now() }, wrappings: [], directory: [], blobs: new Map(), trash: new Map() }
      for (const w of wrappings) vault.wrappings.push(this.newWrapping(w))
      this.vaults.set(id, vault)
      return this.summary(vault)
    })
  }

  deleteVault(id: string) {
    return this.respond(() => {
      this.get(id)
      this.vaults.delete(id)
    })
  }

  listWrappings(id: string) {
    return this.respond(() => [...this.get(id).wrappings])
  }

  addWrapping(id: string, wrapping: NewVaultWrapping) {
    return this.respond(() => {
      const vault = this.get(id)
      if (vault.wrappings.length >= MAX_WRAPPINGS) throw new ApiError('conflict', 'Höchstens 16 Hüllen')
      const added = this.newWrapping(wrapping)
      vault.wrappings.push(added)
      return added
    })
  }

  deleteWrapping(id: string, wrapping: string) {
    return this.respond(() => {
      const vault = this.get(id)
      if (!vault.wrappings.some((w) => w.id === wrapping)) throw new ApiError('not_found', 'Hülle fehlt')
      if (vault.wrappings.length === 1) throw new ApiError('conflict', 'Die letzte Hülle bleibt')
      vault.wrappings = vault.wrappings.filter((w) => w.id !== wrapping)
    })
  }

  getDirectory(id: string, rev?: string) {
    return this.respond(() => {
      const list = this.get(id).directory
      const found = rev === undefined ? list.at(-1) : list.find((d) => d.rev === rev)
      if (rev !== undefined && !found) throw new ApiError('not_found', 'Stand fehlt')
      return found ? { data: found.data.slice(), rev: found.rev } : null
    })
  }

  putDirectory(id: string, data: Uint8Array, ifMatch?: string) {
    return this.respond(() => {
      const vault = this.get(id)
      const current = vault.directory.at(-1)?.rev
      if (ifMatch === undefined && current !== undefined) throw new ApiError('conflict', 'Verzeichnis existiert schon')
      if (ifMatch !== undefined && ifMatch !== current) throw new ApiError('precondition_failed', 'Verzeichnis wurde geändert')
      vault.directory.push({ rev: `d${this.nextId++}`, data: data.slice(), createdAt: this.now() })
      return this.summary(vault)
    })
  }

  listDirectoryVersions(id: string) {
    return this.respond(() =>
      this.get(id)
        .directory.map((d) => ({ id: d.rev, size: d.data.length, createdAt: d.createdAt }))
        .reverse(),
    )
  }

  listBlobs(id: string) {
    return this.respond(() => toBlobs(this.get(id).blobs).sort((a, b) => a.id.localeCompare(b.id)))
  }

  getBlob(id: string, blob: string) {
    return this.respond(() => {
      const found = this.get(id).blobs.get(blob)
      if (!found) throw new ApiError('not_found', 'Blob fehlt')
      return found.data.slice()
    })
  }

  putBlob(id: string, blob: string, data: Uint8Array) {
    return this.respond(() => {
      const vault = this.get(id)
      if (!BLOB_ID.test(blob)) throw new ApiError('invalid_input', 'Blob-ID ungültig')
      if (vault.blobs.has(blob) || vault.trash.has(blob)) throw new ApiError('conflict', 'Blob existiert')
      const stored = { data: data.slice(), createdAt: this.now() }
      vault.blobs.set(blob, stored)
      return { id: blob, size: data.length, createdAt: stored.createdAt }
    })
  }

  deleteBlob(id: string, blob: string) {
    return this.respond(() => {
      const vault = this.get(id)
      const found = vault.blobs.get(blob)
      if (!found) throw new ApiError('not_found', 'Blob fehlt')
      vault.blobs.delete(blob)
      vault.trash.set(blob, { data: found.data, createdAt: this.now() })
    })
  }

  listTrash(id: string) {
    return this.respond(() => toBlobs(this.get(id).trash).sort((a, b) => b.createdAt - a.createdAt))
  }

  restoreBlob(id: string, blob: string) {
    return this.respond(() => {
      const vault = this.get(id)
      const found = vault.trash.get(blob)
      if (!found) throw new ApiError('not_found', 'Nicht im Papierkorb')
      vault.trash.delete(blob)
      const restored = { data: found.data, createdAt: this.now() }
      vault.blobs.set(blob, restored)
      return { id: blob, size: found.data.length, createdAt: restored.createdAt }
    })
  }

  private get(id: string): MockVault {
    const vault = this.vaults.get(id)
    if (!vault) throw new ApiError('not_found', 'Tresor fehlt')
    return vault
  }

  private newWrapping(wrapping: NewVaultWrapping): VaultWrapping {
    if (wrapping.data.length > 4096) throw new ApiError('invalid_input', 'Hülle zu gross')
    return { id: `w${this.nextId++}`, kind: wrapping.kind, label: wrapping.label ?? null, data: wrapping.data.slice(), createdAt: this.now() }
  }

  private summary(v: MockVault): Vault {
    const sum = (list: Iterable<{ data: Uint8Array }>) => [...list].reduce((n, b) => n + b.data.length, 0)
    const current = v.directory.at(-1)
    return {
      ...v.vault,
      directoryRev: current?.rev ?? null,
      usedBytes: sum(v.blobs.values()) + (current?.data.length ?? 0),
      blobs: v.blobs.size,
      trashBytes: sum(v.trash.values()) + sum(v.directory.slice(0, -1)),
    }
  }

  private respond<T>(work: () => T): Promise<T> {
    return new Promise((resolve, reject) => {
      setTimeout(() => {
        try {
          resolve(work())
        } catch (error) {
          reject(error)
        }
      }, this.latencyMs)
    })
  }
}

function toBlobs(map: Map<string, { data: Uint8Array; createdAt: number }>): VaultBlob[] {
  return [...map].map(([id, b]) => ({ id, size: b.data.length, createdAt: b.createdAt }))
}
