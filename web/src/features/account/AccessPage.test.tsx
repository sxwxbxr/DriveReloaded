import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { MockAuthApi } from '../../api/mock/MockAuthApi'
import { renderApp } from '../../test/renderApp'

afterEach(() => vi.restoreAllMocks())

describe('Zugänge', () => {
  it('is reachable from the account menu', async () => {
    const { router } = renderApp()
    await userEvent.click(await screen.findByRole('button', { name: /^Konto/ }))
    await userEvent.click(screen.getByRole('menuitem', { name: 'Zugänge für KI und Geräte' }))
    expect(router.state.location.pathname).toBe('/zugaenge')
    expect(await screen.findByRole('row', { name: /Laptop/ })).toBeInTheDocument()
  })

  it('creates a token and shows its secret once', async () => {
    renderApp('/zugaenge')
    await userEvent.click(await screen.findByRole('button', { name: 'Neuer Zugang' }))
    const form = screen.getByRole('dialog', { name: 'Neuer Zugang' })
    expect(within(form).getByRole('button', { name: 'Anlegen' })).toBeDisabled()
    await userEvent.type(within(form).getByRole('textbox', { name: 'Name' }), 'Claude')
    await userEvent.selectOptions(within(form).getByRole('combobox', { name: 'Art' }), 'KI (MCP)')
    await userEvent.selectOptions(within(form).getByRole('combobox', { name: 'Rechte' }), 'Nur lesen')
    await userEvent.click(within(form).getByRole('button', { name: 'Anlegen' }))

    const secret = await screen.findByRole('dialog', { name: 'Token für „Claude“' })
    expect(within(secret).getByRole('textbox', { name: 'Token' })).toHaveValue('dr_mock_t2')
    expect(within(secret).getByText(/claude mcp add --transport http drivereloaded http:\/\/localhost(:\d+)?\/mcp --header "Authorization: Bearer dr_mock_t2"/)).toBeInTheDocument()
    await userEvent.click(within(secret).getByRole('button', { name: 'Fertig' }))
    expect(screen.queryByDisplayValue('dr_mock_t2')).not.toBeInTheDocument()
    const row = await screen.findByRole('row', { name: /Claude/ })
    expect(row).toHaveTextContent('KI (MCP)')
    expect(row).toHaveTextContent('Nur lesen')
  })

  it('revokes a token after asking', async () => {
    renderApp('/zugaenge')
    await userEvent.click(await screen.findByRole('button', { name: 'Zugang Laptop widerrufen' }))
    const dialog = screen.getByRole('dialog', { name: 'Zugang „Laptop“ widerrufen?' })
    await userEvent.click(within(dialog).getByRole('button', { name: 'Widerrufen' }))
    await waitFor(() => expect(screen.queryByRole('row', { name: /Laptop/ })).not.toBeInTheDocument())
  })

  it('says so when there are no tokens', async () => {
    vi.spyOn(MockAuthApi.prototype, 'tokens').mockResolvedValue([])
    renderApp('/zugaenge')
    expect(await screen.findByText('Keine Zugänge')).toBeInTheDocument()
  })

  it('explains kinds and rights in a collapsed help', async () => {
    renderApp('/zugaenge')
    await userEvent.click(await screen.findByRole('button', { name: 'Neuer Zugang' }))
    const form = screen.getByRole('dialog', { name: 'Neuer Zugang' })
    await userEvent.click(within(form).getByText('Was wähle ich?'))
    expect(within(form).getByText(/DriveReloaded-App auf Windows oder Mac/)).toBeVisible()
  })

  it('tells a device where the server address and token go', async () => {
    renderApp('/zugaenge')
    await userEvent.click(await screen.findByRole('button', { name: 'Neuer Zugang' }))
    const form = screen.getByRole('dialog', { name: 'Neuer Zugang' })
    await userEvent.type(within(form).getByRole('textbox', { name: 'Name' }), 'Laptop')
    await userEvent.click(within(form).getByRole('button', { name: 'Anlegen' }))
    const secret = await screen.findByRole('dialog', { name: 'Token für „Laptop“' })
    expect(within(secret).getByText(/DriveReloaded-App/)).toBeInTheDocument()
    expect(within(secret).getByText(window.location.origin)).toBeInTheDocument()
  })

  it('explains Claude and ChatGPT connectors and warns while only reachable privately', async () => {
    renderApp('/zugaenge')
    await userEvent.click(await screen.findByText('In Claude oder ChatGPT verbinden'))
    expect(screen.getByRole('note')).toHaveTextContent('Geht noch nicht')
    expect(screen.getAllByText(`${window.location.origin}/mcp`)).toHaveLength(2)
    expect(screen.getByRole('link', { name: 'direkt öffnen' })).toHaveAttribute('href', 'https://claude.ai/customize/connectors')
  })
})
