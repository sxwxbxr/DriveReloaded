import type { AdminApi } from './AdminApi'
import type { DriveApi } from './DriveApi'
import { MockAdminApi } from './mock/MockAdminApi'
import { MockDriveApi } from './mock/MockDriveApi'

export interface Apis {
  drive: DriveApi
  admin: AdminApi
}

/**
 * Einziger Ort, der entscheidet, woher die Daten kommen. Solange der Server die Endpunkte
 * aus `docs/api/openapi.yaml` noch nicht liefert, laufen alle Ansichten gegen Mock-Daten.
 */
export function createApis(): Apis {
  return { drive: new MockDriveApi({ latencyMs: 120 }), admin: new MockAdminApi() }
}
