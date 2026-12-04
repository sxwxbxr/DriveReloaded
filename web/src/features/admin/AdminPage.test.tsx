import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { MockAdminApi } from '../../api/mock/MockAdminApi'
import { ApiError } from '../../api/types'
import { renderApp } from '../../test/renderApp'

const card = (name: string) => screen.getByRole('region', { name })

afterEach(() => vi.restoreAllMocks())

describe('Admin-Seite', () => {
  it('is reachable from the drive header for admins', async () => {
    const { router } = renderApp()
    await userEvent.click(await screen.findByRole('link', { name: 'Verwaltung' }))
    expect(router.state.location.pathname).toBe('/verwaltung')
    expect(await screen.findByRole('heading', { name: 'Verwaltung' })).toBeInTheDocument()
  })

  it('shows disk health and system values', async () => {
    renderApp('/verwaltung')
    await screen.findByRole('region', { name: 'Plattenzustand' })
    expect(within(card('Plattenzustand')).getByText('Gut')).toBeInTheDocument()
    expect(within(card('Plattenzustand')).getByText("7.528 h")).toBeInTheDocument()
    expect(within(card('Laufzeit')).getByText('6 Tage 4 h')).toBeInTheDocument()
  })

  it('switches maintenance mode and shows it in the header', async () => {
    renderApp('/verwaltung')
    const toggle = await screen.findByRole('switch', { name: 'Wartungsmodus' })
    expect(toggle).toHaveAttribute('aria-checked', 'false')
    await userEvent.click(toggle)
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Wartungsmodus einschalten?' })).getByRole('button', { name: 'Einschalten' }))
    expect(await screen.findByText('Wartungsmodus', { selector: 'header *' })).toBeInTheDocument()
    expect(screen.getByRole('switch', { name: 'Wartungsmodus' })).toHaveAttribute('aria-checked', 'true')
    await userEvent.click(screen.getByRole('switch', { name: 'Wartungsmodus' }))
    await waitFor(() => expect(screen.getByRole('switch', { name: 'Wartungsmodus' })).toHaveAttribute('aria-checked', 'false'))
  })

  it('asks before restarting the service', async () => {
    renderApp('/verwaltung')
    await userEvent.click(await screen.findByRole('button', { name: 'Dienst neu starten' }))
    const dialog = screen.getByRole('dialog', { name: 'DriveReloaded neu starten?' })
    await userEvent.click(within(dialog).getByRole('button', { name: 'Neu starten' }))
    expect(await screen.findByRole('status')).toHaveTextContent('Gestartet')
  })

  it('marks days below 99 % availability', async () => {
    renderApp('/verwaltung')
    const days = within(await screen.findByRole('list', { name: 'Erreichbarkeit je Tag' })).getAllByRole('listitem')
    expect(days).toHaveLength(30)
    expect(days[21]!.className).toMatch(/dayLow/)
    expect(days[0]!.className).toMatch(/dayNone/)
  })

  it('asks before restarting the service', async () => {
    renderApp('/verwaltung')
    await userEvent.click(await screen.findByRole('button', { name: 'Dienst neu starten' }))
    await userEvent.click(within(screen.getByRole('dialog', { name: 'DriveReloaded neu starten?' })).getByRole('button', { name: 'Neu starten' }))
    expect(await screen.findByRole('status')).toHaveTextContent('Gestartet')
  })

  it('lists disk usage by area, largest first', async () => {
    renderApp('/verwaltung')
    const items = within(await screen.findByRole('region', { name: 'Belegung' })).getAllByRole('listitem')
    expect(items.map((li) => li.firstChild?.textContent)).toEqual([
      'SeyaNutzer', 'DocumentsBibliothek', 'Andere DatenSonstiges', 'DownloadsBibliothek', 'Versionen', 'Papierkorb',
    ])
  })

  it('shows error rates per window and highlights high rates', async () => {
    renderApp('/verwaltung')
    const webdav = (await screen.findByRole('rowheader', { name: 'WebDAV' })).closest('tr')!
    expect(within(webdav).getByText('0,9 %')).toBeInTheDocument()
    expect(webdav.className).toMatch(/warnRow/)
    await userEvent.click(screen.getByRole('button', { name: '7 Tage' }))
    expect(await within(card('Fehlerquote')).findByText('2.226')).toBeInTheDocument()
  })

  it('invites a user, shows the link once and revokes the invite', async () => {
    renderApp('/verwaltung')
    await userEvent.click(within(await screen.findByRole('region', { name: 'Einladungen' })).getByRole('button', { name: 'Einladen' }))
    const form = screen.getByRole('dialog', { name: 'Nutzer einladen' })
    await userEvent.type(within(form).getByRole('textbox', { name: 'Name' }), 'Mia')
    await userEvent.type(within(form).getByRole('textbox', { name: 'Kontingent in GB' }), '0')
    expect(within(form).getByRole('button', { name: 'Einladen' })).toBeDisabled()
    await userEvent.type(within(form).getByRole('textbox', { name: 'Kontingent in GB' }), ',5')
    await userEvent.click(within(form).getByRole('button', { name: 'Einladen' }))
    const link = await screen.findByRole('dialog', { name: 'Einladungslink' })
    expect(within(link).getByRole('textbox', { name: 'Link' })).toHaveValue('https://drive.sweber.dev/einladung/i1')
    await userEvent.click(within(link).getByRole('button', { name: 'Fertig' }))
    expect(await within(card('Einladungen')).findByText('512 MB')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Einladung Mia zurückziehen' }))
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Einladung zurückziehen?' })).getByRole('button', { name: 'Zurückziehen' }))
    await waitFor(() => expect(within(card('Einladungen')).queryByRole('table')).not.toBeInTheDocument())
  })

  it('invites an existing account to add a passkey', async () => {
    renderApp('/verwaltung')
    await userEvent.click(within(await screen.findByRole('region', { name: 'Einladungen' })).getByRole('button', { name: 'Einladen' }))
    const form = screen.getByRole('dialog', { name: 'Nutzer einladen' })
    await userEvent.selectOptions(within(form).getByRole('combobox', { name: 'Für' }), await within(form).findByRole('option', { name: 'Passkey für Mia' }))
    expect(within(form).queryByRole('textbox', { name: 'Name' })).not.toBeInTheDocument()
    await userEvent.click(within(form).getByRole('button', { name: 'Einladen' }))
    await userEvent.click(within(await screen.findByRole('dialog', { name: 'Einladungslink' })).getByRole('button', { name: 'Fertig' }))
    expect(await within(card('Einladungen')).findByRole('row', { name: /Mia/ })).toHaveTextContent('Passkey für Konto')
  })

  it('ends a session', async () => {
    renderApp('/verwaltung')
    await userEvent.click(await screen.findByRole('button', { name: 'Sitzung Gemini CLI beenden' }))
    expect(await screen.findByRole('cell', { name: 'MacBook Air' })).toBeInTheDocument()
    expect(screen.queryByRole('cell', { name: 'Gemini CLI' })).not.toBeInTheDocument()
  })

  it('shows empty and error states per card', async () => {
    vi.spyOn(MockAdminApi.prototype, 'sessions').mockRejectedValue(new ApiError('internal', 'kaputt'))
    renderApp('/verwaltung')
    expect(await within(await screen.findByRole('region', { name: 'Verbunden' })).findByRole('alert')).toHaveTextContent('Sitzungen nicht verfügbar')
    expect(await within(card('Einladungen')).findByText('Keine offenen Einladungen')).toBeInTheDocument()
  })

  it('creates a library and rejects a taken name', async () => {
    renderApp('/verwaltung')
    await userEvent.click(await screen.findByRole('button', { name: 'Neue Bibliothek' }))
    const dialog = () => screen.getByRole('dialog', { name: 'Neue Bibliothek' })
    await userEvent.type(within(dialog()).getByRole('textbox', { name: 'Name' }), 'Documents')
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Anlegen' }))
    expect(await within(dialog()).findByRole('alert')).toHaveTextContent('Name bereits vorhanden')
    await userEvent.clear(within(dialog()).getByRole('textbox', { name: 'Name' }))
    await userEvent.type(within(dialog()).getByRole('textbox', { name: 'Name' }), 'Fotos')
    await userEvent.click(within(dialog()).getByRole('button', { name: 'Anlegen' }))
    const row = await within(card('Bibliotheken')).findByRole('row', { name: /Fotos/ })
    expect(row).toHaveTextContent('Seya (Schreiben)')
  })

  it('changes, removes and adds library members', async () => {
    renderApp('/verwaltung')
    await userEvent.click(await screen.findByRole('button', { name: 'Mitglieder von Downloads' }))
    const dialog = screen.getByRole('dialog', { name: 'Mitglieder von Downloads' })
    await userEvent.selectOptions(within(dialog).getByRole('combobox', { name: 'Recht von Mia' }), 'write')
    await waitFor(() => expect(within(card('Bibliotheken')).getByRole('row', { name: /Downloads/ })).toHaveTextContent('Mia (Schreiben)'))
    await userEvent.click(within(dialog).getByRole('button', { name: 'Mia entfernen' }))
    await waitFor(() => expect(within(dialog).queryByRole('row', { name: /Mia/ })).not.toBeInTheDocument())
    await userEvent.selectOptions(await within(dialog).findByRole('combobox', { name: 'Nutzer' }), 'Jonas')
    await userEvent.click(within(dialog).getByRole('button', { name: 'Aufnehmen' }))
    await waitFor(() => expect(within(card('Bibliotheken')).getByRole('row', { name: /Downloads/ })).toHaveTextContent('Jonas (Lesen)'))
  })

  it('marks admin invites', async () => {
    vi.spyOn(MockAdminApi.prototype, 'invites').mockResolvedValue([
      { id: 'i9', name: null, quotaBytes: null, isAdmin: true, existingAccount: false, createdAt: 1_764_700_000, expiresAt: 1_764_786_400 },
    ])
    renderApp('/verwaltung')
    const row = await within(card('Einladungen')).findByRole('row', { name: /Wählt die Person selbst/ })
    expect(row).toHaveTextContent('Admin')
    expect(row).toHaveTextContent('Unbegrenzt')
  })
})
