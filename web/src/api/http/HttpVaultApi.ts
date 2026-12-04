import type { components } from '../schema.gen'
import { NetworkError } from '../types'
import type { NewVaultWrapping, Vault, VaultApi, VaultBlob, VaultWrapping } from '../VaultApi'
import { apiUrl, errorFromStatus, requestJson } from './request'

type WireVault = components['schemas']['Vault']
type WireWrapping = components['schemas']['Wrapping']
type WireBlob = components['schemas']['VaultBlob']

const path = (vault: string, rest = '') => `/vaults/${encodeURIComponent(vault)}${rest}`

/** Spricht mit `/api/vaults` nach Vertrag S11. */
export class HttpVaultApi implements VaultApi {
  async listVaults() {
    return (await requestJson<WireVault[]>('GET', apiUrl('/vaults'))).map(toVault)
  }

  async createVault(name: string, wrappings: NewVaultWrapping[]) {
    return toVault(await requestJson<WireVault>('POST', apiUrl('/vaults'), { name, wrappings: wrappings.map(toWireWrapping) }))
  }

  async deleteVault(vault: string) {
    await requestJson('DELETE', apiUrl(path(vault)))
  }

  async listWrappings(vault: string) {
    return (await requestJson<WireWrapping[]>('GET', apiUrl(path(vault, '/wrappings')))).map(toWrapping)
  }

  async addWrapping(vault: string, wrapping: NewVaultWrapping) {
    return toWrapping(await requestJson<WireWrapping>('POST', apiUrl(path(vault, '/wrappings')), toWireWrapping(wrapping)))
  }

  async deleteWrapping(vault: string, wrapping: string) {
    await requestJson('DELETE', apiUrl(path(vault, `/wrappings/${encodeURIComponent(wrapping)}`)))
  }

  async getDirectory(vault: string, rev?: string) {
    const response = await send('GET', apiUrl(path(vault, '/directory'), { rev }), undefined, [404])
    if (response.status === 404) return null
    const etag = response.headers.get('ETag')
    if (!etag) throw new Error('Verzeichnis ohne ETag')
    return { data: new Uint8Array(await response.arrayBuffer()), rev: revFromEtag(etag) }
  }

  async putDirectory(vault: string, data: Uint8Array, ifMatch?: string) {
    return toVault(await (await send('PUT', apiUrl(path(vault, '/directory'), { if_match: ifMatch }), data)).json())
  }

  async listDirectoryVersions(vault: string) {
    return requestJson<WireBlob[]>('GET', apiUrl(path(vault, '/directory/versions'))).then((list) => list.map(toBlob))
  }

  async listBlobs(vault: string) {
    return requestJson<WireBlob[]>('GET', apiUrl(path(vault, '/blobs'))).then((list) => list.map(toBlob))
  }

  async getBlob(vault: string, blob: string) {
    return new Uint8Array(await (await send('GET', apiUrl(path(vault, `/blobs/${encodeURIComponent(blob)}`)))).arrayBuffer())
  }

  async putBlob(vault: string, blob: string, data: Uint8Array) {
    // shortcut: ganzer Blob in einer Anfrage, Cloudflare lässt höchstens 100 MB durch; tus mit vault/blob, sobald grosse Dateien in den Tresor sollen
    return toBlob(await (await send('PUT', apiUrl(path(vault, `/blobs/${encodeURIComponent(blob)}`)), data)).json())
  }

  async deleteBlob(vault: string, blob: string) {
    await requestJson('DELETE', apiUrl(path(vault, `/blobs/${encodeURIComponent(blob)}`)))
  }

  async listTrash(vault: string) {
    return requestJson<WireBlob[]>('GET', apiUrl(path(vault, '/trash'))).then((list) => list.map(toBlob))
  }

  async restoreBlob(vault: string, blob: string) {
    return toBlob(await requestJson<WireBlob>('POST', apiUrl(path(vault, `/trash/${encodeURIComponent(blob)}/restore`))))
  }
}

/** Binäre Anfrage; Fehler wie bei `requestJson`, ausser den Statuscodes in `allow`. */
async function send(method: string, url: string, body?: Uint8Array, allow: number[] = []): Promise<Response> {
  const response = await fetch(url, {
    method,
    credentials: 'same-origin',
    headers: body ? { 'Content-Type': 'application/octet-stream' } : undefined,
    body: body as BodyInit | undefined,
  }).catch(() => {
    throw new NetworkError()
  })
  if (!response.ok && !allow.includes(response.status)) {
    throw errorFromStatus(response.status, await response.json().catch(() => null), response.statusText)
  }
  return response
}

/** `"abc"` oder `W/"abc"` → `abc`; der Server nennt den Stand ohne Anführungszeichen auch im if_match. */
function revFromEtag(etag: string): string {
  return etag.replace(/^W\//, '').replace(/^"(.*)"$/, '$1')
}

function toVault(wire: WireVault): Vault {
  return {
    id: wire.id,
    name: wire.name,
    createdAt: wire.created_at,
    directoryRev: wire.directory_rev,
    usedBytes: wire.used_bytes,
    blobs: wire.blobs,
    trashBytes: wire.trash_bytes,
  }
}

function toWrapping(wire: WireWrapping): VaultWrapping {
  return { id: wire.id, kind: wire.kind, label: wire.label ?? null, data: fromBase64(wire.data), createdAt: wire.created_at }
}

function toWireWrapping(wrapping: NewVaultWrapping) {
  return { kind: wrapping.kind, label: wrapping.label ?? null, data: toBase64(wrapping.data) }
}

function toBlob(wire: WireBlob): VaultBlob {
  return { id: wire.id, size: wire.size, createdAt: wire.created_at }
}

export function toBase64(bytes: Uint8Array): string {
  let binary = ''
  for (const byte of bytes) binary += String.fromCharCode(byte)
  return btoa(binary)
}

export function fromBase64(text: string): Uint8Array {
  return Uint8Array.from(atob(text), (c) => c.charCodeAt(0))
}
