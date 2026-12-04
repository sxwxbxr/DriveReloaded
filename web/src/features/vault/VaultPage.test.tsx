import { configure, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { renderApp } from '../../test/renderApp'
import { lockVault, setUnlockedVault } from '../../vault/session'
import { loadVaultCrypto } from '../../vault/crypto'
import { pickWords } from '../../vault/pickWords'

// jsdom lädt das WASM nicht per fetch; hier kommt es direkt von der Platte.
vi.mock('../../vault/crypto', async (importOriginal) => {
  const real = await importOriginal<typeof import('../../vault/crypto')>()
  const wasm = await import('../../vault/wasm/vault.js')
  const { readFileSync } = await import('node:fs')
  wasm.initSync({ module: readFileSync('src/vault/wasm/vault_bg.wasm') })
  return { ...real, loadVaultCrypto: async () => wasm }
})

afterEach(lockVault)

// Echtes Argon2id (64 MB, 3 Durchgänge) dauert unter Last in CI mehrere Sekunden pro Ableitung.
vi.setConfig({ testTimeout: 30_000 })
configure({ asyncUtilTimeout: 10_000 })

describe('VaultPage', () => {
  it('creates a vault only after the recovery words are noted, then locks and unlocks it', async () => {
    const user = userEvent.setup()
    renderApp('/tresor')

    await user.type(await screen.findByLabelText('Passphrase'), 'Velo fahren am See')
    await user.type(screen.getByLabelText('Passphrase wiederholen'), 'Velo fahren am See')
    await user.click(screen.getByRole('button', { name: 'Weiter' }))

    const list = await screen.findByRole('list', { name: 'Wiederherstellungsschlüssel' })
    const words = within(list).getAllByRole('listitem').map((li) => li.textContent)
    expect(words).toHaveLength(24)
    await user.click(screen.getByRole('button', { name: 'Aufgeschrieben, weiter' }))
    expect(screen.queryByRole('list', { name: 'Wiederherstellungsschlüssel' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Tresor anlegen' })).toBeDisabled()
    const checks = screen.getAllByLabelText(/^Wort \d+$/)
    expect(checks).toHaveLength(3)
    for (const input of checks) {
      const n = Number(input.getAttribute('aria-label')!.split(' ')[1])
      await user.type(input, 'falsch')
      await user.clear(input)
      await user.type(input, ` ${words[n - 1]!.toUpperCase()}`)
    }
    await user.click(screen.getByRole('button', { name: 'Tresor anlegen' }))

    await user.click(await screen.findByRole('button', { name: 'Sperren' }))
    await user.type(await screen.findByLabelText('Passphrase'), 'falsch falsch')
    await user.click(screen.getByRole('button', { name: 'Entsperren' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Passt nicht')

    await user.clear(screen.getByLabelText('Passphrase'))
    await user.type(screen.getByLabelText('Passphrase'), 'Velo fahren am See')
    await user.click(screen.getByRole('button', { name: 'Entsperren' }))
    await user.click(await screen.findByRole('button', { name: 'Sperren' }))

    await user.click(await screen.findByRole('button', { name: 'Wiederherstellungsschlüssel verwenden' }))
    await user.type(screen.getByLabelText('Wiederherstellungsschlüssel'), words.join(' ').toUpperCase())
    await user.click(screen.getByRole('button', { name: 'Entsperren' }))
    expect(await screen.findByRole('button', { name: 'Sperren' })).toBeInTheDocument()
  })

  it('refuses short or mismatching passphrases', async () => {
    const user = userEvent.setup()
    renderApp('/tresor')
    await user.type(await screen.findByLabelText('Passphrase'), 'kurz')
    await user.type(screen.getByLabelText('Passphrase wiederholen'), 'kurz')
    expect(screen.getByRole('button', { name: 'Weiter' })).toBeDisabled()
    await user.type(screen.getByLabelText('Passphrase'), ' aber länger')
    expect(screen.getByText('Stimmt nicht überein')).toBeInTheDocument()
    await waitFor(() => expect(screen.getByRole('button', { name: 'Weiter' })).toBeDisabled())
  })
})

describe('pickWords', () => {
  it('picks distinct sorted numbers in range', () => {
    for (let i = 0; i < 50; i++) {
      const picked = pickWords(24, 3)
      expect(new Set(picked).size).toBe(3)
      expect(picked).toEqual([...picked].sort((a, b) => a - b))
      expect(picked.every((n) => n >= 0 && n < 24)).toBe(true)
    }
  })
})

describe('VaultBrowser', () => {
  it('uploads into folders, hides names from the server and deletes', async () => {
    const user = userEvent.setup()
    const { vault } = renderApp('/ablage')
    const crypto = await loadVaultCrypto()
    const key = crypto.VaultKey.generate()
    const created = await vault.createVault('Tresor', [{ kind: 'recovery', data: crypto.wrapRecovery(key).data }])
    setUnlockedVault(created.id, key)
    await user.click(await screen.findByRole('link', { name: 'Tresor' }))
    expect(screen.queryByRole('button', { name: 'Neu' })).not.toBeInTheDocument()

    await user.click(await screen.findByRole('button', { name: 'Neuer Ordner' }))
    await user.clear(screen.getByLabelText('Name'))
    await user.type(screen.getByLabelText('Name'), 'Steuern{Enter}')
    await user.dblClick(await screen.findByText('Steuern'))
    await user.upload(screen.getByTestId('vault-upload'), new File(['geheim'], 'Lohnausweis.pdf'))
    expect(await screen.findByText('Lohnausweis.pdf')).toBeInTheDocument()

    const sealed = await vault.getDirectory(created.id)
    expect(new TextDecoder().decode(sealed!.data)).not.toContain('Lohnausweis')

    await user.click(screen.getByRole('button', { name: 'Tresor' }))
    await user.pointer({ keys: '[MouseRight]', target: screen.getByText('Steuern') })
    await user.click(await screen.findByRole('menuitem', { name: 'Löschen' }))
    await waitFor(() => expect(screen.queryByText('Steuern')).not.toBeInTheDocument())
    expect((await vault.listTrash(created.id))).toHaveLength(1)

    await user.click(screen.getByRole('button', { name: 'Frühere Stände' }))
    const restore = await screen.findAllByRole('button', { name: /^Stand vom .* wiederherstellen$/ })
    await user.click(restore[0]!)
    expect(await screen.findByText('Steuern')).toBeInTheDocument()
    expect(await vault.listTrash(created.id)).toEqual([])
  })
})
