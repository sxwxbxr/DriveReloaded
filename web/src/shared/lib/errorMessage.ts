import { isApiError, NetworkError } from '../../api/types'

/**
 * Kurzer Text zu einem Fehler aus der API; `fallback`, wenn kein bekannter Code passt.
 * Texte nach Fehlercode, nie nach der Servermeldung (siehe CONTRIBUTING.md).
 */
export function errorMessage(error: unknown, fallback: string): string {
  if (error instanceof NetworkError) return 'Keine Verbindung zum Server'
  // Der Browser meldet so ein abgebrochenes oder abgelaufenes Passkey-Fenster.
  if (error instanceof DOMException && error.name === 'NotAllowedError') return 'Passkey abgebrochen'
  if (isApiError(error, 'payload_too_large')) return 'Zu gross'
  if (isApiError(error, 'insufficient_storage')) return 'Kein Speicherplatz mehr'
  if (isApiError(error, 'maintenance')) return 'Wartung, bitte später erneut versuchen'
  if (isApiError(error, 'conflict')) return 'Name bereits vorhanden'
  if (isApiError(error, 'invalid_input')) return 'Ungültiger Name'
  if (isApiError(error, 'precondition_failed')) return 'Inzwischen geändert, bitte neu laden'
  if (isApiError(error, 'not_found')) return 'Nicht mehr vorhanden'
  if (isApiError(error, 'forbidden')) return 'Keine Berechtigung'
  return fallback
}
