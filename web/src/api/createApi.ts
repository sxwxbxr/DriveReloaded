import type { DriveApi } from './DriveApi'
import { HttpDriveApi } from './http/HttpDriveApi'
import { MockDriveApi } from './mock/MockDriveApi'

/**
 * Einziger Ort, der entscheidet, woher die Daten kommen. `VITE_API=http` spricht mit dem
 * Server; ohne Angabe laufen alle Ansichten gegen Mock-Daten, bis der Server die
 * geplanten Endpunkte aus `docs/api/openapi.yaml` liefert.
 */
export function createApi(): DriveApi {
  return import.meta.env.VITE_API === 'http' ? new HttpDriveApi() : new MockDriveApi({ latencyMs: 120 })
}
