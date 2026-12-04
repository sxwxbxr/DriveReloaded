import { createContext, useContext } from 'react'
import type { VaultApi } from '../api/VaultApi'

export const VaultApiContext = createContext<VaultApi | null>(null)

export function useVaultApi(): VaultApi {
  const api = useContext(VaultApiContext)
  if (!api) throw new Error('useVaultApi braucht einen ApiProvider')
  return api
}
