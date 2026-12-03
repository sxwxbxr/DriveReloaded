import { isApiError, NetworkError } from '../../api/types'

/** Wartezeiten vor dem 2., 3. und 4. Versuch; danach gilt der Fehler. */
export const RETRY_DELAYS_MS = [1_000, 4_000, 15_000]

/** Abbruch der Verbindung oder 5xx (auch eine Fehlerseite von tailscale serve): kann beim nächsten Mal klappen. */
export function isTransient(error: unknown): boolean {
  return error instanceof NetworkError || isApiError(error, 'internal')
}

/** Führt `run` aus und wiederholt es bei vorübergehenden Fehlern; `attempt` zählt ab 0. */
export async function retrying<T>(
  run: (attempt: number) => Promise<T>,
  signal: AbortSignal,
  onRetry: (attempt: number) => void,
  delays: readonly number[] = RETRY_DELAYS_MS,
): Promise<T> {
  for (let attempt = 0; ; attempt++) {
    try {
      return await run(attempt)
    } catch (error) {
      if (signal.aborted || attempt >= delays.length || !isTransient(error)) throw error
      onRetry(attempt + 1)
      await sleep(delays[attempt]!, signal)
    }
  }
}

function sleep(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal.aborted) return reject(signal.reason)
    const timer = setTimeout(resolve, ms)
    signal.addEventListener(
      'abort',
      () => {
        clearTimeout(timer)
        reject(signal.reason)
      },
      { once: true },
    )
  })
}

/** Lässt höchstens `max` Aufgaben gleichzeitig laufen; die übrigen warten der Reihe nach. */
export function createLimiter(max: number) {
  let active = 0
  const waiting: (() => void)[] = []
  return async function limit<T>(task: () => Promise<T>): Promise<T> {
    if (active < max) active++
    else await new Promise<void>((resolve) => waiting.push(resolve))
    try {
      return await task()
    } finally {
      // Den Platz direkt weitergeben, damit kein Neuer dazwischenrutscht.
      const next = waiting.shift()
      if (next) next()
      else active--
    }
  }
}
