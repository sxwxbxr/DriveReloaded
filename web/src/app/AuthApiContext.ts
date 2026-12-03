import { createContext, useContext } from 'react'
import type { AuthApi } from '../api/AuthApi'

export const AuthApiContext = createContext<AuthApi | null>(null)

export function useAuthApi(): AuthApi {
  const api = useContext(AuthApiContext)
  if (!api) throw new Error('useAuthApi braucht einen ApiProvider')
  return api
}
