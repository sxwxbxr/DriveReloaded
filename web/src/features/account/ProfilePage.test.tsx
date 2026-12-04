import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import { renderApp } from '../../test/renderApp'

describe('Profil', () => {
  it('shows the account and ends an own session', async () => {
    renderApp('/ablage')
    await userEvent.click(await screen.findByRole('button', { name: /^Konto/ }))
    await userEvent.click(screen.getByRole('menuitem', { name: 'Profil' }))

    const profile = await screen.findByRole('region', { name: 'Profil' })
    expect(within(profile).getByText('Max. Grösse pro Upload')).toBeInTheDocument()
    expect(within(profile).getByRole('link', { name: 'Für KI und Geräte verwalten' })).toHaveAttribute('href', '/zugaenge')

    const sessions = await screen.findByRole('region', { name: 'Verbunden' })
    expect(within(sessions).queryByRole('columnheader', { name: 'Nutzer' })).not.toBeInTheDocument()
    expect(await within(sessions).findByText('Gemini CLI')).toBeInTheDocument()
    expect(within(sessions).queryByText('Mias iPad')).not.toBeInTheDocument()
    expect(within(sessions).getByRole('row', { name: /Home-PC · Chrome/ })).toHaveTextContent('Dieses Gerät')
    const before = (await within(sessions).findAllByRole('button', { name: /beenden$/ })).length
    await userEvent.click(within(sessions).getAllByRole('button', { name: /beenden$/ })[0]!)
    await waitFor(() => expect(within(sessions).queryAllByRole('button', { name: /beenden$/ })).toHaveLength(before - 1))
  })

  it('adds, renames and removes passkeys but keeps the last one', async () => {
    renderApp('/profil')
    const card = await screen.findByRole('region', { name: 'Passkeys' })
    await within(card).findByRole('row', { name: /Home-PC/ })

    await userEvent.click(within(card).getByRole('button', { name: 'Passkey hinzufügen' }))
    await userEvent.type(screen.getByRole('textbox', { name: 'Name' }), 'iPhone')
    await userEvent.click(screen.getByRole('button', { name: 'Weiter' }))
    await within(card).findByRole('row', { name: /iPhone/ })

    await userEvent.click(within(card).getByRole('button', { name: 'Passkey iPhone umbenennen' }))
    const input = screen.getByRole('textbox', { name: 'Name' })
    await userEvent.clear(input)
    await userEvent.type(input, 'Handy')
    await userEvent.click(screen.getByRole('button', { name: 'Umbenennen' }))
    await within(card).findByRole('row', { name: /Handy/ })

    await userEvent.click(within(card).getByRole('button', { name: 'Passkey Handy entfernen' }))
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Passkey „Handy“ entfernen?' })).getByRole('button', { name: 'Entfernen' }))
    await waitFor(() => expect(within(card).queryByRole('row', { name: /Handy/ })).not.toBeInTheDocument())

    await userEvent.click(within(card).getByRole('button', { name: 'Passkey Home-PC entfernen' }))
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Passkey „Home-PC“ entfernen?' })).getByRole('button', { name: 'Entfernen' }))
    expect(await within(card).findByRole('alert')).toHaveTextContent('Der letzte Passkey bleibt')
    expect(within(card).getByRole('row', { name: /Home-PC/ })).toBeInTheDocument()
  })

  it('sets and removes the display name shown in the header', async () => {
    renderApp('/profil')
    const input = await screen.findByRole('textbox', { name: 'Anzeigename' })
    await userEvent.type(input, '  Seya W. ')
    await userEvent.click(screen.getByRole('button', { name: 'Speichern' }))
    expect(await screen.findByRole('button', { name: 'Konto Seya W.' })).toBeInTheDocument()
    expect(input).toHaveValue('Seya W.')
    expect(screen.queryByRole('button', { name: 'Speichern' })).not.toBeInTheDocument()

    await userEvent.clear(input)
    await userEvent.click(screen.getByRole('button', { name: 'Speichern' }))
    expect(await screen.findByRole('button', { name: 'Konto Seya' })).toBeInTheDocument()
  })

  it('keeps an emoji whole as the avatar letter', async () => {
    renderApp('/profil')
    await userEvent.type(await screen.findByRole('textbox', { name: 'Anzeigename' }), '🦊 Fuchs')
    await userEvent.click(screen.getByRole('button', { name: 'Speichern' }))
    expect(await screen.findByRole('button', { name: 'Konto 🦊 Fuchs' })).toHaveTextContent(/^🦊$/)
  })

  it('switches the colour theme and remembers it', async () => {
    renderApp('/profil')
    const select = await screen.findByRole('combobox', { name: 'Darstellung' })
    expect(select).toHaveValue('system')
    await userEvent.selectOptions(select, 'Dunkel')
    expect(document.documentElement.dataset.theme).toBe('dark')
    expect(localStorage.getItem('theme')).toBe('dark')
    await userEvent.selectOptions(select, 'Wie System')
    expect(document.documentElement.dataset.theme).toBeUndefined()
  })
})
