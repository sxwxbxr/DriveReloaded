import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { renderApp } from '../../test/renderApp'
import { lockVault } from '../../vault/session'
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
