import type { AdminApi } from './AdminApi'
import type { AuthApi } from './AuthApi'
import type { DriveApi } from './DriveApi'
import { HttpAdminApi } from './http/HttpAdminApi'
import { HttpAuthApi } from './http/HttpAuthApi'
import { HttpDriveApi } from './http/HttpDriveApi'
import { MockAdminApi } from './mock/MockAdminApi'
import { MockAuthApi } from './mock/MockAuthApi'
import { MockDriveApi } from './mock/MockDriveApi'

export interface Apis {
  drive: DriveApi
  admin: AdminApi
  auth: AuthApi
}

/**
 * Einziger Ort, der entscheidet, woher die Daten kommen. Standard ist der Rust-Server unter
 * `/api`; `VITE_API=mock` (`npm run dev:mock`) zeigt die Oberfläche ohne Server mit Mock-Daten.
 */
export function createApis(): Apis {
  const http = import.meta.env.VITE_API !== 'mock'
  if (http) return { drive: new HttpDriveApi(), admin: new HttpAdminApi(), auth: new HttpAuthApi() }
  const drive = new MockDriveApi({ latencyMs: 120 })
  return { drive, admin: new MockAdminApi(), auth: new MockAuthApi(drive) }
}
