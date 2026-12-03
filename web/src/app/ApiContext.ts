import { createContext, useContext } from 'react'
import type { DriveApi } from '../api/DriveApi'

export const ApiContext = createContext<DriveApi | null>(null)

export function useApi(): DriveApi {
  const api = useContext(ApiContext)
  if (!api) throw new Error('useApi braucht einen ApiProvider')
  return api
}
