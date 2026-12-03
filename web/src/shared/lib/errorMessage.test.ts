import { describe, expect, it } from 'vitest'
import { ApiError, NetworkError } from '../../api/types'
import { errorMessage } from './errorMessage'

describe('errorMessage', () => {
  it('names known codes and falls back otherwise', () => {
    expect(errorMessage(new ApiError('maintenance', 'x'), 'Fehler')).toBe('Wartung, bitte später erneut versuchen')
    expect(errorMessage(new ApiError('conflict', 'x'), 'Fehler')).toBe('Name bereits vorhanden')
    expect(errorMessage(new ApiError('forbidden', 'x'), 'Fehler')).toBe('Keine Berechtigung')
    expect(errorMessage(new NetworkError(), 'Fehler')).toBe('Keine Verbindung zum Server')
    expect(errorMessage(new ApiError('payload_too_large', 'x'), 'Fehler')).toBe('Zu gross')
    expect(errorMessage(new DOMException('x', 'NotAllowedError'), 'Fehler')).toBe('Passkey abgebrochen')
    expect(errorMessage(new ApiError('insufficient_storage', 'x'), 'Fehler')).toBe('Kein Speicherplatz mehr')
    expect(errorMessage(new ApiError('internal', 'x'), 'Fehler')).toBe('Fehler')
    expect(errorMessage(new TypeError('Failed to fetch'), 'Fehler')).toBe('Fehler')
  })
})
