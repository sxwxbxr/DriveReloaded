import type { DriveApi } from './DriveApi'
import { MockDriveApi } from './mock/MockDriveApi'

/**
 * Einziger Ort, der entscheidet, woher die Daten kommen. Solange die API-Beschreibung
 * des Servers fehlt, laufen alle Ansichten gegen Mock-Daten.
 */
export function createApi(): DriveApi {
  return new MockDriveApi({ latencyMs: 120 })
}
