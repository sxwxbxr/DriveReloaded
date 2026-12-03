import { useCallback, useEffect, useRef, useState } from 'react'
import type { DriveApi } from '../../api/DriveApi'
import type { DriveEntry } from '../../api/types'
import { isApiError } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import { errorMessage } from '../../shared/lib/errorMessage'
import { formatBytes } from '../../shared/lib/format'
import { createLimiter, RETRY_DELAYS_MS, retrying } from '../../shared/lib/retry'
import { freeName, joinPath, parentOf, segmentsOf } from '../../shared/lib/paths'

export interface UploadItem {
  id: number
  name: string
  loaded: number
  total: number
  status: 'running' | 'done' | 'failed' | 'canceled'
  error?: string
  /** Läuft gerade der wievielte Wiederholungsversuch nach einem Verbindungsfehler. */
  retry?: number
  /** Fehlgeschlagen, lässt sich aber von Hand erneut versuchen. */
  retriable?: boolean
  /** Nicht gesendet, weil schon gleich auf dem Server. */
  unchanged?: boolean
}

interface Pending {
  file: File
  parentPath: string
}

/** Antwort auf „Datei existiert schon“; `skip` lässt die Datei aus. */
export type ReplaceChoice = 'replace' | 'keep' | 'skip'

/** `forAll` übernimmt die Wahl für die übrigen Dateien desselben Auftrags. */
export interface ReplaceAnswer {
  choice: ReplaceChoice
  forAll: boolean
}

/** Was sich die Dateien eines Auftrags teilen: angelegte Ordner, gelesene Ordnerinhalte, „Für alle“-Wahl. */
interface Batch {
  knownFolders: Set<string>
  listings: Map<string, DriveEntry[]>
  choice?: ReplaceChoice
}

let nextUploadId = 1

// Verknüpfungen aus „Google Drive für Desktop“: Platzhalter ohne Inhalt, der Browser kann sie meist nicht lesen.
const GOOGLE_LINK = /\.(gdoc|gsheet|gslides|gform|gdraw|gmap|gsite|gjam)$/i

/** Die lokale Datei liess sich nicht lesen; ein neuer Versuch hilft nicht. */
class UnreadableFile extends Error {}

/** Liest das erste Byte, denn ein Lesefehler beim Senden sähe sonst aus wie ein Verbindungsabbruch. */
async function ensureReadable(file: File): Promise<void> {
  await file
    .slice(0, 1)
    .arrayBuffer()
    .catch(() => {
      throw new UnreadableFile()
    })
}

// Viele gleichzeitige Uploads überlasten den Pi bzw. tailscale serve; gilt für alle Uploads im Tab.
const limitUploads = createLimiter(3)

/** Zielordner einer Datei. Beim Ordner-Upload liefert der Browser den relativen Pfad mit. */
export function targetFolder(parentPath: string, file: File): string {
  return segmentsOf(parentOf(file.webkitRelativePath)).reduce(joinPath, parentPath)
}

async function ensureFolder(api: DriveApi, path: string, known: Set<string>): Promise<void> {
  let current = ''
  for (const name of segmentsOf(path)) {
    const next = joinPath(current, name)
    if (!known.has(next)) {
      await api.createFolder(current, name).catch(async (error: unknown) => {
        // Ein vorhandener Ordner ist in Ordnung, eine gleichnamige Datei nicht.
        if (!isApiError(error, 'conflict') || !(await isFolder(api, current, name))) throw error
      })
      known.add(next)
    }
    current = next
  }
}

/**
 * Gleiche Grösse und auf dem Server nicht älter als lokal: schon hochgeladen und seither unverändert.
 * shortcut: vergleicht ohne Inhalt (der Vertrag hätte `blake3`), eine gleich grosse Änderung mit
 * zurückgesetztem Änderungsdatum fällt durch; ausbauen, wenn das real vorkommt.
 */
function sameFile(existing: DriveEntry, file: File): boolean {
  return !existing.isDir && existing.size === file.size && existing.modified >= Math.floor(file.lastModified / 1000)
}

async function isFolder(api: DriveApi, parent: string, name: string): Promise<boolean> {
  const siblings = await api.listFolder(parent)
  return siblings.some((entry) => entry.isDir && entry.name.toLowerCase() === name.toLowerCase())
}

/**
 * Lädt Dateien nacheinander hoch und meldet den Fortschritt jeder Datei. Gibt es den Namen im
 * Zielordner schon, entscheidet `askReplace`: ersetzen (mit `if_match`) oder als Kopie behalten.
 * Verbindungsfehler und 5xx werden mit Wartezeit wiederholt, danach lässt sich von Hand neu starten.
 */
export function useUploads(onUploaded: () => void, askReplace: (name: string) => Promise<ReplaceAnswer>, retryDelays: readonly number[] = RETRY_DELAYS_MS) {
  const api = useApi()
  const [items, setItems] = useState<UploadItem[]>([])
  const controllers = useRef(new Map<number, AbortController>())
  // Die Datei bleibt bis zum Erfolg gemerkt, damit „Erneut versuchen“ sie nochmal senden kann.
  const pending = useRef(new Map<number, Pending>())
  const running = items.some((item) => item.status === 'running')

  // Schliessen oder Neuladen des Tabs bricht laufende Uploads ab; der Browser fragt dann nach.
  useEffect(() => {
    if (!running) return
    const warn = (event: BeforeUnloadEvent) => event.preventDefault()
    window.addEventListener('beforeunload', warn)
    return () => window.removeEventListener('beforeunload', warn)
  }, [running])

  const update = useCallback((id: number, patch: Partial<UploadItem>) => {
    setItems((all) => all.map((item) => (item.id === id ? { ...item, ...patch } : item)))
  }, [])

  const ask = useCallback(
    async (name: string, batch: Batch) => {
      const { choice, forAll } = await askReplace(name)
      if (forAll) batch.choice = choice
      return choice
    },
    [askReplace],
  )

  const drop = useCallback((id: number) => {
    pending.current.delete(id)
    setItems((all) => all.filter((i) => i.id !== id))
  }, [])

  const uploadOne = useCallback(
    async (id: number, { file, parentPath }: Pending, batch: Batch) => {
      const { knownFolders, listings } = batch
      const signal = controllers.current.get(id)!.signal
      const onRetry = (retry: number) => update(id, { retry, loaded: 0 })
      const transient = <T,>(run: (attempt: number) => Promise<T>) => retrying(run, signal, onRetry, retryDelays)
      try {
        signal.throwIfAborted()
        await ensureReadable(file)
        const folder = targetFolder(parentPath, file)
        await transient(() => ensureFolder(api, folder, knownFolders))
        const siblings = listings.get(folder) ?? (await transient(() => api.listFolder(folder)))
        listings.set(folder, siblings)
        const existing = siblings.find((e) => e.name === file.name)
        let upload = file
        let ifMatch: string | undefined
        if (existing) {
          // Beim erneuten Hochladen eines Ordners gehen so nur neue und geänderte Dateien raus.
          if (sameFile(existing, file)) {
            pending.current.delete(id)
            return update(id, { status: 'done', loaded: file.size, unchanged: true })
          }
          const choice = existing.isDir ? 'keep' : (batch.choice ?? (await ask(file.name, batch)))
          if (choice === 'skip') return drop(id)
          if (choice === 'replace') ifMatch = existing.rev
          else upload = new File([file], freeName(file.name, (n) => siblings.some((e) => e.name === n)), { type: file.type })
        }
        const progress = (p: { loadedBytes: number; totalBytes: number }) => update(id, { loaded: p.loadedBytes, total: p.totalBytes, retry: undefined })
        const saved = await transient((attempt) =>
          limitUploads(() => api.upload(folder, upload, progress, ifMatch, signal)).catch((error: unknown) =>
            attempt > 0 ? arrivedEarlier(api, folder, upload, error) : Promise.reject(error),
          ),
        )
        listings.set(folder, [...siblings.filter((e) => e.id !== saved.id), saved])
        pending.current.delete(id)
        update(id, { status: 'done', loaded: file.size, retry: undefined })
        onUploaded()
      } catch (error) {
        if (signal.aborted) {
          pending.current.delete(id)
          update(id, { status: 'canceled', retry: undefined })
        } else if (error instanceof UnreadableFile) {
          update(id, { status: 'failed', error: 'Datei kann nicht gelesen werden', retry: undefined, retriable: false })
        } else update(id, { status: 'failed', error: errorMessage(error, 'Fehlgeschlagen'), retry: undefined, retriable: true })
      } finally {
        controllers.current.delete(id)
      }
    },
    [api, ask, drop, onUploaded, retryDelays, update],
  )

  const start = useCallback(
    async (files: File[], parentPath: string, maxBytes = Infinity) => {
      const queued = files.map((file) => ({
        file,
        item: { id: nextUploadId++, name: file.name, loaded: 0, total: file.size, status: 'running' as const },
      }))
      setItems((all) => [...queued.map((q) => q.item), ...all])
      const batch: Batch = { knownFolders: new Set(segmentsOf(parentPath).map((_, i, all) => all.slice(0, i + 1).join('/'))), listings: new Map() }
      for (const { item } of queued) controllers.current.set(item.id, new AbortController())
      for (const { file, item } of queued) {
        // Vorab prüfen, statt Gigabytes hochzuladen und dann ein 413 zu bekommen.
        const refused =
          file.size > maxBytes
            ? `Zu gross, höchstens ${formatBytes(maxBytes)}`
            : GOOGLE_LINK.test(file.name)
              ? 'Google-Verknüpfung ohne Inhalt. In Google als Office oder PDF exportieren'
              : undefined
        if (refused) {
          controllers.current.delete(item.id)
          update(item.id, { status: 'failed', error: refused })
          continue
        }
        pending.current.set(item.id, { file, parentPath })
        await uploadOne(item.id, { file, parentPath }, batch)
      }
    },
    [update, uploadOne],
  )

  /** Startet fehlgeschlagene Uploads neu, mit frischem Blick auf die Zielordner. */
  const retry = useCallback(
    async (ids: number[]) => {
      const again = ids.filter((id) => pending.current.has(id))
      for (const id of again) {
        controllers.current.set(id, new AbortController())
        update(id, { status: 'running', loaded: 0, error: undefined, retriable: undefined })
      }
      const batch: Batch = { knownFolders: new Set(), listings: new Map() }
      for (const id of again) await uploadOne(id, pending.current.get(id)!, batch)
    },
    [update, uploadOne],
  )

  const clear = useCallback(() => {
    setItems((all) => all.filter((item) => item.status === 'running'))
    for (const item of items) if (item.status !== 'running') pending.current.delete(item.id)
  }, [items])
  /** Bricht einen laufenden oder noch wartenden Upload ab; Fertiges bleibt. */
  const cancel = useCallback((id: number) => controllers.current.get(id)?.abort(), [])

  return { items, start, clear, cancel, retry }
}

/**
 * Riss die Verbindung erst nach dem Speichern, meldet der nächste Versuch `conflict` bzw.
 * `precondition_failed`. Liegt die Datei mit gleicher Grösse schon da, war der erste Versuch erfolgreich.
 */
async function arrivedEarlier(api: DriveApi, folder: string, file: File, error: unknown): Promise<DriveEntry> {
  if (!isApiError(error, 'conflict') && !isApiError(error, 'precondition_failed')) throw error
  const saved = (await api.listFolder(folder)).find((e) => e.name === file.name && !e.isDir && e.size === file.size)
  if (!saved) throw error
  return saved
}
