import { useEffect, useState } from 'react'
import { isApiError, type DriveEntry } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import type { Section } from './sections'

type LoadState =
  | { status: 'loading' }
  | { status: 'ready'; entries: DriveEntry[] }
  | { status: 'error'; message: string }

interface Loaded {
  view: string
  state: LoadState
}

/**
 * Lädt die Einträge eines Bereichs (oder der Suche). `revision` erhöhen, um nach einer Änderung neu zu laden.
 * Antworten auf überholte Anfragen werden verworfen.
 */
export function useEntries(section: Section, scope: string, revision: number): LoadState {
  const api = useApi()
  const view = `${section.id}:${scope}`
  const [loaded, setLoaded] = useState<Loaded | null>(null)

  useEffect(() => {
    let current = true
    section
      .load(api, scope)
      .then((entries) => current && setLoaded({ view, state: { status: 'ready', entries } }))
      .catch((error: unknown) => {
        const message = isApiError(error, 'not_found')
          ? 'Nicht gefunden'
          : isApiError(error, 'maintenance')
            ? 'Wartung, bitte später erneut versuchen'
            : 'Laden fehlgeschlagen'
        if (current) setLoaded({ view, state: { status: 'error', message } })
      })
    return () => {
      current = false
    }
  }, [api, section, scope, view, revision])

  // Beim Neuladen bleibt die bisherige Liste stehen, bei einem Ordnerwechsel nicht.
  return loaded?.view === view ? loaded.state : { status: 'loading' }
}
