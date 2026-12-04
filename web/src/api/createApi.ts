import type { AdminApi } from './AdminApi'
import type { AuthApi } from './AuthApi'
import type { DriveApi } from './DriveApi'
import type { VaultApi } from './VaultApi'
import { HttpAdminApi } from './http/HttpAdminApi'
import { HttpAuthApi } from './http/HttpAuthApi'
import { HttpDriveApi } from './http/HttpDriveApi'
import { HttpVaultApi } from './http/HttpVaultApi'
import { MockAdminApi } from './mock/MockAdminApi'
import { MockAuthApi } from './mock/MockAuthApi'
import { MockDriveApi } from './mock/MockDriveApi'
import { MockVaultApi } from './mock/MockVaultApi'

export interface Apis {
  drive: DriveApi
  admin: AdminApi
  auth: AuthApi
  vault: VaultApi
}

/**
 * Einziger Ort, der entscheidet, woher die Daten kommen. Standard ist der Rust-Server unter
 * `/api`; der Modus `mock` (`npm run dev:mock`) zeigt die Oberfläche ohne Server mit Mock-Daten.
 */
export function createApis(): Apis {
  const http = import.meta.env.MODE !== 'mock'
  if (http) return { drive: new HttpDriveApi(), admin: new HttpAdminApi(), auth: new HttpAuthApi(), vault: new HttpVaultApi() }
  const drive = new MockDriveApi({ latencyMs: 120 })
  return { drive, admin: new MockAdminApi(undefined, drive), auth: new MockAuthApi(drive), vault: new MockVaultApi({ latencyMs: 120 }) }
}
