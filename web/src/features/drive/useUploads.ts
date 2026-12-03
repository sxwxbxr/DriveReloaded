import { useCallback, useState } from 'react'
import type { DriveApi } from '../../api/DriveApi'
import { isApiError } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import { joinPath, parentOf, segmentsOf } from '../../shared/lib/paths'

export interface UploadItem {
  id: number
  name: string
  loaded: number
  total: number
  status: 'running' | 'done' | 'failed'
}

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

/** Lädt Dateien nacheinander hoch und meldet den Fortschritt jeder Datei. */
export function useUploads(onUploaded: () => void) {
  const api = useApi()
  const [items, setItems] = useState<UploadItem[]>([])

  const update = useCallback((id: number, patch: Partial<UploadItem>) => {
    setItems((all) => all.map((item) => (item.id === id ? { ...item, ...patch } : item)))
  }, [])

  const start = useCallback(
    async (files: File[], parentPath: string) => {
      const queued = files.map((file) => ({
        file,
        item: { id: nextUploadId++, name: file.name, loaded: 0, total: file.size, status: 'running' as const },
      }))
      setItems((all) => [...queued.map((q) => q.item), ...all])
      const knownFolders = new Set(segmentsOf(parentPath).map((_, i, all) => all.slice(0, i + 1).join('/')))
      for (const { file, item } of queued) {
        try {
          const folder = targetFolder(parentPath, file)
          await ensureFolder(api, folder, knownFolders)
          await api.upload(folder, file, (p) => update(item.id, { loaded: p.loadedBytes, total: p.totalBytes }))
          update(item.id, { status: 'done', loaded: file.size })
          onUploaded()
        } catch {
          update(item.id, { status: 'failed' })
        }
      }
    },
    [api, onUploaded, update],
  )

  const clear = useCallback(() => setItems((all) => all.filter((item) => item.status === 'running')), [])

  return { items, start, clear }
}
