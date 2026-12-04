import type { components } from '../schema.gen'
import { ApiError, NetworkError, type UploadProgress } from '../types'
import { apiUrl, errorFromStatus, parseXhrError } from './request'

type WireEntry = components['schemas']['Entry']

/** Ab dieser Grösse in Stücken: Cloudflare lässt höchstens 100 MB je Anfrage durch. */
export const TUS_FROM_BYTES = 90 * 1024 * 1024
/** Vom Vertrag empfohlen (POST /uploads). */
export const TUS_CHUNK_BYTES = 50 * 1024 * 1024

const TUS = { 'Tus-Resumable': '1.0.0' }

type Sent = { offset: number } | { entry: WireEntry }

/** Angefangene Uploads, damit sie auch nach Neuladen der Seite dort weiterlaufen, wo der Server steht. */
const STORE_KEY = 'drivereloaded.uploads'
/** So lange hält der Server einen angefangenen Upload (`Upload-Expires`). */
const KEEP_MS = 24 * 3600 * 1000
type Remembered = Record<string, { location: string; at: number }>

// Ziel und if_match gehören zum Schlüssel: der Server hat sie beim Anlegen festgehalten.
// Grösse und Änderungszeit erkennen dieselbe Datei wieder, wenn sie nach Neuladen erneut gewählt wird.
function fingerprint(path: string, file: File, ifMatch?: string): string {
  return JSON.stringify([path, file.size, file.lastModified, ifMatch ?? null])
}

// Je Datei im laufenden Fenster der zuletzt benutzte Schlüssel, um einen nicht mehr passenden Upload freizugeben.
const lastKey = new WeakMap<File, string>()

let support: Promise<boolean> | undefined

/** Fragt einmal per OPTIONS, ob der Server /uploads kann; solange nicht, bleibt es bei PUT /files. */
export function tusSupported(): Promise<boolean> {
  support ??= fetch(apiUrl('/uploads'), { method: 'OPTIONS', credentials: 'same-origin' })
    .then((response) => response.headers.get('Tus-Version')?.split(',').includes('1.0.0') ?? false)
    .catch(() => {
      support = undefined // Netzfehler: beim nächsten Upload erneut fragen
      return false
    })
  return support
}

/** Lädt `file` nach tus 1.0.0 hoch und gibt den eingesetzten Eintrag zurück (Antwort aufs letzte Stück). */
export async function tusUpload(
  path: string,
  file: File,
  onProgress?: (progress: UploadProgress) => void,
  ifMatch?: string,
  signal?: AbortSignal,
  chunkBytes = TUS_CHUNK_BYTES,
): Promise<WireEntry> {
  const key = fingerprint(path, file, ifMatch)
  signal?.addEventListener('abort', () => discard(key), { once: true })
  const earlier = lastKey.get(file)
  // Anderes Ziel oder anderes if_match (z. B. „Ersetzen“ nach einem 412): der alte Upload passt nicht mehr.
  if (earlier !== undefined && earlier !== key) discard(earlier)
  lastKey.set(file, key)
  let location = loadRemembered()[key]?.location
  let offset = location ? await currentOffset(location, signal) : undefined
  if (location === undefined || offset === undefined) {
    location = await create(path, file.size, ifMatch, signal)
    remember(key, location)
    offset = 0
  }
  for (;;) {
    const from: number = offset
    const chunk = file.slice(from, Math.min(from + chunkBytes, file.size))
    const sent: Sent = await appendChunk(location, from, chunk, (loaded) => onProgress?.({ loadedBytes: from + loaded, totalBytes: file.size }), signal).catch(
      async (error: unknown) => {
        // 409: Server hat einen anderen Stand (z. B. Stück kam an, Antwort nicht). Einmal per HEAD abgleichen.
        if (!(error instanceof ApiError && error.code === 'conflict')) throw error
        const actual = await currentOffset(location!, signal)
        if (actual === undefined || actual === from) throw error
        return { offset: actual }
      },
    )
    if ('entry' in sent) {
      remember(key, null)
      return sent.entry
    }
    offset = sent.offset
  }
}

async function create(path: string, length: number, ifMatch: string | undefined, signal?: AbortSignal): Promise<string> {
  const metadata = [`path ${base64(path)}`, ...(ifMatch ? [`if_match ${base64(ifMatch)}`] : [])].join(',')
  const response = await send(apiUrl('/uploads'), { method: 'POST', headers: { ...TUS, 'Upload-Length': String(length), 'Upload-Metadata': metadata }, signal })
  const location = response.headers.get('Location')
  if (!location) throw new ApiError('internal', 'Upload ohne Adresse angelegt')
  return location
}

/** Stand auf dem Server; `undefined`, wenn der Upload verfallen oder unbekannt ist (dann neu anlegen). */
async function currentOffset(location: string, signal?: AbortSignal): Promise<number | undefined> {
  const response = await fetch(location, { method: 'HEAD', headers: TUS, credentials: 'same-origin', signal }).catch((error: unknown) => {
    throw signal?.aborted ? error : new NetworkError()
  })
  if (response.status === 404) return undefined
  if (!response.ok) throw errorFromStatus(response.status, null, response.statusText)
  const offset = Number(response.headers.get('Upload-Offset'))
  if (!Number.isSafeInteger(offset) || offset < 0) throw new ApiError('internal', 'Ungültiger Upload-Stand')
  return offset
}

/** XMLHttpRequest statt fetch, weil nur er Upload-Fortschritt meldet. */
function appendChunk(
  location: string,
  offset: number,
  chunk: Blob,
  onLoaded: (bytes: number) => void,
  signal?: AbortSignal,
): Promise<Sent> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) return reject(new DOMException('Abgebrochen', 'AbortError'))
    const xhr = new XMLHttpRequest()
    xhr.open('PATCH', location)
    xhr.setRequestHeader('Tus-Resumable', '1.0.0')
    xhr.setRequestHeader('Upload-Offset', String(offset))
    xhr.setRequestHeader('Content-Type', 'application/offset+octet-stream')
    xhr.upload.onprogress = (e) => onLoaded(e.loaded)
    xhr.onerror = () => reject(new NetworkError())
    xhr.onabort = () => reject(new DOMException('Abgebrochen', 'AbortError'))
    signal?.addEventListener('abort', () => xhr.abort(), { once: true })
    xhr.onload = () => {
      if (xhr.status >= 400) return reject(parseXhrError(xhr))
      try {
        // Letztes Stück: 200 mit dem eingesetzten Eintrag; sonst 204 mit neuem Stand.
        if (xhr.status === 200) return resolve({ entry: JSON.parse(xhr.responseText) as WireEntry })
        const next = Number(xhr.getResponseHeader('Upload-Offset'))
        if (!Number.isSafeInteger(next) || next <= offset) throw new Error('kein Fortschritt')
        resolve({ offset: next })
      } catch {
        reject(new ApiError('internal', 'Ungültige Antwort'))
      }
    }
    xhr.send(chunk)
  })
}

/** Abgebrochen: angefangene Daten auf dem Server gleich freigeben statt 24 h liegen lassen. */
function discard(key: string) {
  const location = loadRemembered()[key]?.location
  remember(key, null)
  if (location) void fetch(location, { method: 'DELETE', headers: TUS, credentials: 'same-origin' }).catch(() => undefined)
}

async function send(url: string, init: RequestInit): Promise<Response> {
  const response = await fetch(url, { ...init, credentials: 'same-origin' }).catch((error: unknown) => {
    throw init.signal?.aborted ? error : new NetworkError()
  })
  if (!response.ok) throw errorFromStatus(response.status, await response.json().catch(() => null), response.statusText)
  return response
}

function base64(text: string): string {
  return btoa(String.fromCharCode(...new TextEncoder().encode(text)))
}

/** Ohne Speicher (privates Fenster, gesperrt) geht nur das Fortsetzen nach Neuladen verloren. */
function loadRemembered(): Remembered {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(STORE_KEY) ?? '{}')
    return parsed && typeof parsed === 'object' ? (parsed as Remembered) : {}
  } catch {
    return {}
  }
}

/** `null` vergisst den Eintrag; Verfallenes fliegt bei jedem Schreiben mit raus. */
function remember(key: string, location: string | null) {
  const now = Date.now()
  const kept = Object.entries(loadRemembered()).filter(([k, v]) => k !== key && typeof v?.location === 'string' && now - v.at < KEEP_MS)
  if (location) kept.push([key, { location, at: now }])
  try {
    localStorage.setItem(STORE_KEY, JSON.stringify(Object.fromEntries(kept)))
  } catch {
    // siehe loadRemembered
  }
}
