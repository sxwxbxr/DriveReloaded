import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import { renderApp } from '../../test/renderApp'

describe('Von mir geteilt', () => {
  it('lists own shares and ends one after asking', async () => {
    const { api } = renderApp('/ablage')
    const [notes] = await api.listFolder('').then((all) => all.filter((e) => e.name === 'Notizen.txt'))
    await api.share(notes!, 'Mia', 'read')

    await userEvent.click(await screen.findByRole('button', { name: /^Konto/ }))
    await userEvent.click(screen.getByRole('menuitem', { name: 'Von mir geteilt' }))
    const row = await screen.findByRole('row', { name: /Notizen\.txt/ })
    expect(row).toHaveTextContent('Mia')
    expect(row).toHaveTextContent('Lesen')

    await userEvent.click(within(row).getByRole('button', { name: 'Freigabe Notizen.txt für Mia beenden' }))
    await userEvent.click(within(screen.getByRole('dialog', { name: 'Freigabe für Mia beenden?' })).getByRole('button', { name: 'Beenden' }))
    await waitFor(() => expect(screen.queryByRole('row', { name: /Notizen\.txt/ })).not.toBeInTheDocument())
    expect(api.shares).toEqual([])
    expect(await screen.findByText('Nichts geteilt')).toBeInTheDocument()
  })
})
