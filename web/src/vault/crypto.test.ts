// @vitest-environment node
import { readFileSync } from 'node:fs'
import { beforeAll, describe, expect, it } from 'vitest'
import { initSync } from './wasm/vault.js'
import * as vault from './wasm/vault.js'
import { vaultCryptoErrorCode } from './crypto'

// Node lädt das WASM nicht per fetch; im Test kommt es direkt von der Platte.
beforeAll(() => {
  initSync({ module: readFileSync(new URL('./wasm/vault_bg.wasm', import.meta.url)) })
})

describe('vault-crypto im Browser', () => {
  it('packt den Tresorschlüssel per Wiederherstellungsschlüssel ein und wieder aus', () => {
    const key = vault.VaultKey.generate()
    const recovery = vault.wrapRecovery(key)
    expect(recovery.words.split(' ')).toHaveLength(24)
    expect(vault.describeWrapping(recovery.data).kind).toBe('recovery')

    const sealed = vault.encryptFile(key, new TextEncoder().encode('Hallo Tresor'))
    const unlocked = vault.unlockWithRecovery(recovery.data, recovery.words.toUpperCase())
    expect(new TextDecoder().decode(vault.decryptFile(unlocked, sealed))).toBe('Hallo Tresor')
  })

  it('nennt Passkey-Daten und meldet Fehler als Code', () => {
    const key = vault.VaultKey.generate()
    const salt = vault.newPrfSalt()
    const data = vault.wrapPasskey(key, new Uint8Array([1, 2, 3]), salt, new Uint8Array(32).fill(7))
    const info = vault.describeWrapping(data)
    expect(info.kind).toBe('passkey')
    expect(info.credentialId).toEqual(new Uint8Array([1, 2, 3]))
    expect(info.prfSalt).toEqual(salt)

    let error: unknown
    try {
      vault.unlockWithPrf(data, new Uint8Array(32).fill(8))
    } catch (e) {
      error = e
    }
    expect(vaultCryptoErrorCode(error)).toBe('decrypt')
    expect(() => vault.unlockWithPassphrase(data, 'x')).toThrow('invalid_input')
  })
})
