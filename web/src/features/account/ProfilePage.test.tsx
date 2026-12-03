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
    expect(within(profile).getByText('Grösste Datei')).toBeInTheDocument()
    expect(within(profile).getByRole('link', { name: 'Für KI und Geräte verwalten' })).toHaveAttribute('href', '/zugaenge')

    const sessions = await screen.findByRole('region', { name: 'Verbunden' })
    expect(within(sessions).queryByRole('columnheader', { name: 'Nutzer' })).not.toBeInTheDocument()
    expect(await within(sessions).findByText('Gemini CLI')).toBeInTheDocument()
    expect(within(sessions).queryByText('Mias iPad')).not.toBeInTheDocument()
    const before = (await within(sessions).findAllByRole('button', { name: /beenden$/ })).length
    await userEvent.click(within(sessions).getAllByRole('button', { name: /beenden$/ })[0]!)
    await waitFor(() => expect(within(sessions).queryAllByRole('button', { name: /beenden$/ })).toHaveLength(before - 1))
  })
})
