import type { AdminApi } from './AdminApi'
import type { DriveApi } from './DriveApi'
import { HttpAdminApi } from './http/HttpAdminApi'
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
  return http
    ? { drive: new HttpDriveApi(), admin: new HttpAdminApi() }
    : { drive: new MockDriveApi({ latencyMs: 120 }), admin: new MockAdminApi() }
}
