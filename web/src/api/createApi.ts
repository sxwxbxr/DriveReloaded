import type { AdminApi } from './AdminApi'
import type { DriveApi } from './DriveApi'
import { HttpDriveApi } from './http/HttpDriveApi'
import { MockAdminApi } from './mock/MockAdminApi'
import { MockDriveApi } from './mock/MockDriveApi'

export interface Apis {
  drive: DriveApi
  admin: AdminApi
}

/**
 * Einziger Ort, der entscheidet, woher die Daten kommen. `VITE_API=http` spricht mit dem
 * Server; ohne Angabe laufen alle Ansichten gegen Mock-Daten, bis der Server die
 * geplanten Endpunkte aus `docs/api/openapi.yaml` liefert.
 */
export function createApis(): Apis {
  const http = import.meta.env.VITE_API === 'http'
  // shortcut: die Admin-Seite bleibt auf dem Mock, bis ihre HTTP-Anbindung folgt.
  return { drive: http ? new HttpDriveApi() : new MockDriveApi({ latencyMs: 120 }), admin: new MockAdminApi() }
}
