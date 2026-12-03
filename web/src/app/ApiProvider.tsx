import type { ReactNode } from 'react'
import type { Apis } from '../api/createApi'
import { AdminApiContext } from './AdminApiContext'
import { ApiContext } from './ApiContext'
import { AuthApiContext } from './AuthApiContext'

export function ApiProvider({ apis, children }: { apis: Apis; children: ReactNode }) {
  return (
    <ApiContext.Provider value={apis.drive}>
      <AdminApiContext.Provider value={apis.admin}>
        <AuthApiContext.Provider value={apis.auth}>{children}</AuthApiContext.Provider>
      </AdminApiContext.Provider>
    </ApiContext.Provider>
  )
}
