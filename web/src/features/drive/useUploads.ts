import { useCallback, useEffect, useRef, useState } from 'react'
import type { DriveApi } from '../../api/DriveApi'
import type { DriveEntry } from '../../api/types'
import { isApiError } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import { errorMessage } from '../../shared/lib/errorMessage'
import { formatBytes } from '../../shared/lib/format'
import { freeName, joinPath, parentOf, segmentsOf } from '../../shared/lib/paths'

export interface UploadItem {
  id: number
  name: string
  loaded: number
  total: number
  status: 'running' | 'done' | 'failed' | 'canceled'
  error?: string
}

/** Antwort auf „Datei existiert schon“; `skip` lässt die Datei aus. */
export type ReplaceChoice = 'replace' | 'keep' | 'skip'

let nextUploadId = 1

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

async function isFolder(api: DriveApi, parent: string, name: string): Promise<boolean> {
  const siblings = await api.listFolder(parent)
  return siblings.some((entry) => entry.isDir && entry.name.toLowerCase() === name.toLowerCase())
}

/**
 * Lädt Dateien nacheinander hoch und meldet den Fortschritt jeder Datei. Gibt es den Namen im
 * Zielordner schon, entscheidet `askReplace`: ersetzen (mit `if_match`) oder als Kopie behalten.
 */
export function useUploads(onUploaded: () => void, askReplace: (name: string) => Promise<ReplaceChoice>) {
  const api = useApi()
  const [items, setItems] = useState<UploadItem[]>([])
  const controllers = useRef(new Map<number, AbortController>())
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

  const start = useCallback(
    async (files: File[], parentPath: string, maxBytes = Infinity) => {
      const queued = files.map((file) => ({
        file,
        item: { id: nextUploadId++, name: file.name, loaded: 0, total: file.size, status: 'running' as const },
      }))
      for (const { item } of queued) controllers.current.set(item.id, new AbortController())
      setItems((all) => [...queued.map((q) => q.item), ...all])
      const knownFolders = new Set(segmentsOf(parentPath).map((_, i, all) => all.slice(0, i + 1).join('/')))
      const listings = new Map<string, DriveEntry[]>()
      for (const { file, item } of queued) {
        const signal = controllers.current.get(item.id)!.signal
        try {
          signal.throwIfAborted()
          // Vorab prüfen, statt Gigabytes hochzuladen und dann ein 413 zu bekommen.
          if (file.size > maxBytes) {
            update(item.id, { status: 'failed', error: `Zu gross, höchstens ${formatBytes(maxBytes)}` })
            continue
          }
          const folder = targetFolder(parentPath, file)
          await ensureFolder(api, folder, knownFolders)
          const siblings = listings.get(folder) ?? (await api.listFolder(folder))
          listings.set(folder, siblings)
          const existing = siblings.find((e) => e.name === file.name)
          let upload = file
          let ifMatch: string | undefined
          if (existing) {
            const choice = existing.isDir ? 'keep' : await askReplace(file.name)
            if (choice === 'skip') {
              setItems((all) => all.filter((i) => i.id !== item.id))
              continue
            }
            if (choice === 'replace') ifMatch = existing.rev
            else upload = new File([file], freeName(file.name, (n) => siblings.some((e) => e.name === n)), { type: file.type })
          }
          const progress = (p: { loadedBytes: number; totalBytes: number }) => update(item.id, { loaded: p.loadedBytes, total: p.totalBytes })
          const saved = await api.upload(folder, upload, progress, ifMatch, signal)
          listings.set(folder, [...siblings.filter((e) => e.id !== saved.id), saved])
          update(item.id, { status: 'done', loaded: file.size })
          onUploaded()
        } catch (error) {
          if (signal.aborted) update(item.id, { status: 'canceled' })
          else update(item.id, { status: 'failed', error: errorMessage(error, 'Fehlgeschlagen') })
        } finally {
          controllers.current.delete(item.id)
        }
      }
    },
    [api, askReplace, onUploaded, update],
  )

  const clear = useCallback(() => setItems((all) => all.filter((item) => item.status === 'running')), [])
  /** Bricht einen laufenden oder noch wartenden Upload ab; Fertiges bleibt. */
  const cancel = useCallback((id: number) => controllers.current.get(id)?.abort(), [])

  return { items, start, clear, cancel }
}
