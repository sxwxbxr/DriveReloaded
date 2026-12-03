import { createContext, useContext } from 'react'
import type { AdminApi } from '../api/AdminApi'

export const AdminApiContext = createContext<AdminApi | null>(null)

export function useAdminApi(): AdminApi {
  const api = useContext(AdminApiContext)
  if (!api) throw new Error('useAdminApi braucht einen AdminApiContext.Provider')
  return api
}
