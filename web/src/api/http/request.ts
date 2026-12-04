import { ApiError, NetworkError, type ApiErrorCode } from '../types'

export const API_BASE = '/api'

/** Baut `/api/<pfad>?a=1`, lässt leere Parameter weg und kodiert Werte. */
export function apiUrl(path: string, query: Record<string, string | number | undefined> = {}): string {
  const params = new URLSearchParams()
  for (const [key, value] of Object.entries(query)) if (value !== undefined) params.set(key, String(value))
  const search = params.toString()
  return `${API_BASE}${path}${search ? `?${search}` : ''}`
}

/** Liest den Fehlercode aus `{"error":{"code","message"}}`; alles andere gilt als `internal`. */
export function errorFromBody(body: unknown, fallbackMessage: string): ApiError {
  const error = (body as { error?: { code?: unknown; message?: unknown } } | null)?.error
  const code = typeof error?.code === 'string' ? (error.code as ApiErrorCode) : 'internal'
  return new ApiError(code, typeof error?.message === 'string' ? error.message : fallbackMessage)
}

async function toApiError(response: Response): Promise<ApiError> {
  return errorFromStatus(response.status, await response.json().catch(() => null), response.statusText)
}

/** Wie `errorFromBody`; ein 413 ohne JSON (Grenze vor dem Handler) zählt als `payload_too_large`. */
export function errorFromStatus(status: number, body: unknown, fallbackMessage: string): ApiError {
  const error = errorFromBody(body, fallbackMessage)
  return status === 413 && error.code === 'internal' ? new ApiError('payload_too_large', fallbackMessage) : error
}

/** JSON-Anfrage an den Server. Eine Antwort ohne Inhalt (204, 202) ergibt `undefined`. */
export async function requestJson<T>(method: string, url: string, body?: unknown): Promise<T> {
  const response = await fetch(url, {
    method,
    credentials: 'same-origin',
    headers: body === undefined ? undefined : { 'Content-Type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  }).catch(() => {
    throw new NetworkError()
  })
  if (!response.ok) throw await toApiError(response)
  const text = await response.text()
  return (text === '' ? undefined : JSON.parse(text)) as T
}

/** Fehler aus einer XMLHttpRequest-Antwort; kein JSON (etwa eine Proxy-Fehlerseite) bleibt `internal`. */
export function parseXhrError(xhr: XMLHttpRequest): ApiError {
  let body: unknown = null
  try {
    body = JSON.parse(xhr.responseText)
  } catch {
    // bleibt null
  }
  return errorFromStatus(xhr.status, body, xhr.statusText)
}
