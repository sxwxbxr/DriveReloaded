import init, * as vault from './wasm/vault.js'
import wasmUrl from './wasm/vault_bg.wasm?url'

export type VaultCrypto = typeof vault

/** Fehlercodes aus vault-crypto; der Browser bekommt sie als `Error.message`. */
export type VaultCryptoErrorCode = 'decrypt' | 'invalid_input' | 'random'

let ready: Promise<VaultCrypto> | undefined

/** Lädt das WASM-Modul einmal; erst beim Öffnen des Tresors, nicht beim Seitenstart. */
export function loadVaultCrypto(): Promise<VaultCrypto> {
  ready ??= init({ module_or_path: wasmUrl }).then(
    () => vault,
    (error: unknown) => {
      ready = undefined
      throw error
    },
  )
  return ready
}

export function vaultCryptoErrorCode(error: unknown): VaultCryptoErrorCode | undefined {
  const message = error instanceof Error ? error.message : undefined
  return message === 'decrypt' || message === 'invalid_input' || message === 'random'
    ? message
    : undefined
}
