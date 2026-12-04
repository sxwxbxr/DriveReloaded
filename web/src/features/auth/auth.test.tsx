import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import { safeNext } from '../../app/routes'
import { renderApp } from '../../test/renderApp'

describe('Anmelden', () => {
  it('sends a signed-out visitor to the login and back to the page afterwards', async () => {
    const { api, router } = renderApp('/ablage/Belege')
    api.signedIn = false // greift vor der ersten Antwort von /me
    await waitFor(() => expect(router.state.location.pathname).toBe('/anmelden'))
    expect(router.state.location.search).toBe('?weiter=%2Fablage%2FBelege')
    await userEvent.click(screen.getByRole('button', { name: 'Mit Passkey anmelden' }))
    await waitFor(() => expect(router.state.location.pathname).toBe('/ablage/Belege'))
  })

  it('logs out from the account menu', async () => {
    const { router } = renderApp()
    await userEvent.click(await screen.findByRole('button', { name: 'Konto Seya' }))
    await userEvent.click(screen.getByRole('menuitem', { name: 'Abmelden' }))
    await waitFor(() => expect(router.state.location.pathname).toBe('/anmelden'))
  })

  it('only follows own paths after login', () => {
    expect(safeNext('/ablage/Belege')).toBe('/ablage/Belege')
    expect(safeNext('//evil.example')).toBe('/ablage')
    expect(safeNext('https://evil.example')).toBe('/ablage')
    expect(safeNext(null)).toBe('/ablage')
    expect(safeNext('/\\evil.example')).toBe('/ablage')
    expect(safeNext('/%5Cevil.example')).toBe('/%5Cevil.example')
    expect(safeNext('javascript:alert(1)')).toBe('/ablage')
    expect(safeNext('/ablage/Fotos?q=a#x')).toBe('/ablage/Fotos?q=a#x')
  })
})

describe('Einladung', () => {
  it('creates the account with the suggested name and opens the drive', async () => {
    const { router } = renderApp('/einladung/demo')
    expect(await screen.findByRole('textbox', { name: 'Name' })).toHaveValue('Mia')
    await userEvent.click(screen.getByRole('button', { name: 'Passkey erstellen' }))
    await waitFor(() => expect(router.state.location.pathname).toBe('/ablage'))
  })

  it('adds a passkey to an existing account without asking for a name', async () => {
    const { router } = renderApp('/einladung/umzug')
    expect(await screen.findByRole('heading', { name: 'Passkey hinzufügen' })).toBeInTheDocument()
    expect(screen.getByText('Für das Konto Seya')).toBeInTheDocument()
    expect(screen.queryByRole('textbox', { name: 'Name' })).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Passkey erstellen' }))
    await waitFor(() => expect(router.state.location.pathname).toBe('/ablage'))
  })

  it('rejects an unknown or expired link', async () => {
    renderApp('/einladung/alt')
    expect(await screen.findByRole('alert')).toHaveTextContent('Einladung ungültig oder abgelaufen')
  })

  it('treats an expired link like an unknown one', async () => {
    renderApp('/einladung/abgelaufen')
    expect(await screen.findByRole('alert')).toHaveTextContent('Einladung ungültig oder abgelaufen')
  })

  it('names an invalid user name', async () => {
    renderApp('/einladung/demo')
    const name = await screen.findByRole('textbox', { name: 'Name' })
    await userEvent.clear(name)
    await userEvent.type(name, '.versteckt')
    await userEvent.click(screen.getByRole('button', { name: 'Passkey erstellen' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Name ungültig')
  })
})
