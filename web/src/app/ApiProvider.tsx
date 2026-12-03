import type { ReactNode } from 'react'
import type { DriveApi } from '../api/DriveApi'
import { ApiContext } from './ApiContext'

export function ApiProvider({ api, children }: { api: DriveApi; children: ReactNode }) {
  return <ApiContext.Provider value={api}>{children}</ApiContext.Provider>
}
