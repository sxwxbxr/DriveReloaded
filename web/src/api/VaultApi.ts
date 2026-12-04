import type { components } from './schema.gen'

export type WrappingKind = components['schemas']['WrappingKind']

/** Tresor laut Vertrag S11; der Server sieht nur Name, Grössen und Zeitpunkte. */
export interface Vault {
  id: string
  name: string
  createdAt: number
  /** `null`, solange es kein Verzeichnis gibt. */
  directoryRev: string | null
  usedBytes: number
  blobs: number
  trashBytes: number
}

export interface NewVaultWrapping {
  kind: WrappingKind
  label?: string | null
  /** Hülle im Format von vault-crypto. */
  data: Uint8Array
}

export interface VaultWrapping extends NewVaultWrapping {
  id: string
  label: string | null
  createdAt: number
}

/** Blob, Papierkorb-Eintrag (`createdAt` = Löschzeit) oder Verzeichnisstand (`id` = Stand). */
export interface VaultBlob {
  id: string
  size: number
  createdAt: number
}

export interface SealedDirectory {
  data: Uint8Array
  rev: string
}

/**
 * Speicher des Tresors. Alles hier ist Chiffrat; Ver- und Entschlüsseln macht `src/vault`.
 * Fehler kommen als `ApiError` mit Code (`vault_locked`, `precondition_failed`, `conflict` …).
 */
export interface VaultApi {
  listVaults(): Promise<Vault[]>
  createVault(name: string, wrappings: NewVaultWrapping[]): Promise<Vault>
  deleteVault(id: string): Promise<void>

  listWrappings(vault: string): Promise<VaultWrapping[]>
  addWrapping(vault: string, wrapping: NewVaultWrapping): Promise<VaultWrapping>
  deleteWrapping(vault: string, wrapping: string): Promise<void>

  /** `null`, solange es noch kein Verzeichnis gibt. Mit `rev` ein früherer Stand. */
  getDirectory(vault: string, rev?: string): Promise<SealedDirectory | null>
  /** Ohne `ifMatch` nur für das erste Verzeichnis; sonst 412 `precondition_failed`, wenn jemand schneller war. */
  putDirectory(vault: string, data: Uint8Array, ifMatch?: string): Promise<Vault>
  listDirectoryVersions(vault: string): Promise<VaultBlob[]>

  listBlobs(vault: string): Promise<VaultBlob[]>
  getBlob(vault: string, blob: string): Promise<Uint8Array>
  putBlob(vault: string, blob: string, data: Uint8Array): Promise<VaultBlob>
  deleteBlob(vault: string, blob: string): Promise<void>
  listTrash(vault: string): Promise<VaultBlob[]>
  restoreBlob(vault: string, blob: string): Promise<VaultBlob>
}
