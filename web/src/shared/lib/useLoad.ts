import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'

export type Loaded<T> = { status: 'loading' } | { status: 'ready'; data: T } | { status: 'error'; error: unknown }

/**
 * Lädt Daten beim ersten Rendern und bei jeder Änderung von `key` neu; `reload` lädt
 * ohne Schlüsselwechsel neu. Bis dahin bleibt der alte Stand sichtbar.
 */
export function useLoad<T>(load: () => Promise<T>, key: string): [Loaded<T>, () => void] {
  const [state, setState] = useState<Loaded<T>>({ status: 'loading' })
  const [revision, setRevision] = useState(0)
  // `load` ist meist eine Inline-Funktion; neu geladen wird nur über `key` und `reload`.
  const latestLoad = useRef(load)
  useLayoutEffect(() => {
    latestLoad.current = load
  })

  useEffect(() => {
    let current = true
    latestLoad
      .current()
      .then((data) => current && setState({ status: 'ready', data }))
      .catch((error: unknown) => current && setState({ status: 'error', error }))
    return () => {
      current = false
    }
  }, [key, revision])

  const reload = useCallback(() => setRevision((r) => r + 1), [])
  return [state, reload]
}
