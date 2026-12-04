import { useSyncExternalStore } from 'react'
import type { VaultKey } from './wasm/vault.js'

export interface UnlockedVault {
  vaultId: string
  key: VaultKey
}

// Der Schlüssel lebt nur im Speicher dieses Tabs: Schliessen sperrt (Entscheid Seya, 4.12.).
let current: UnlockedVault | null = null
const listeners = new Set<() => void>()

function emit() {
  for (const listener of listeners) listener()
}

export function setUnlockedVault(vaultId: string, key: VaultKey) {
  current?.key.free()
  current = { vaultId, key }
  emit()
}

/** Gibt den Schlüssel frei; `free()` überschreibt ihn im WASM-Speicher. */
export function lockVault() {
  current?.key.free()
  current = null
  emit()
}

export function useUnlockedVault(): UnlockedVault | null {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    () => current,
  )
}
