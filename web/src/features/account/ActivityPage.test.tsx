import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import type { Activity } from '../../api/types'
import { renderApp } from '../../test/renderApp'

describe('Aktivität', () => {
  it('describes own changes and their access', async () => {
    renderApp('/ablage')
    await userEvent.click(await screen.findByRole('button', { name: /^Konto/ }))
    await userEvent.click(screen.getByRole('menuitem', { name: 'Aktivität' }))
    expect(await screen.findByRole('row', { name: /Notizen\.txt/ })).toHaveTextContent(/Hochgeladen\s*Web/)
    expect(screen.getByRole('row', { name: /Scan\.pdf/ })).toHaveTextContent(/Verschoben nach Belege\s*KI/)
    expect(screen.getByRole('row', { name: /Fotos/ })).toHaveTextContent(/Geteilt mit Mia\s*Gerät/)
    expect(screen.queryByRole('button', { name: 'Ältere laden' })).not.toBeInTheDocument()
  })

  it('loads older pages until one is not full', async () => {
    const { api } = renderApp('/aktivitaet')
    const many = Array.from({ length: 70 }, (_, i): Activity => ({ id: 100 - i, at: 1, user: 'Seya', via: 'session', action: 'move', path: `A/${100 - i}.txt`, to: `A/neu${100 - i}.txt` }))
    // Der Mock antwortet erst nach einem Takt; bis dahin sind die 70 Einträge da.
    api.activity.splice(0, api.activity.length, ...many)
    const table = await screen.findByRole('table')
    expect(within(table).getAllByRole('row')).toHaveLength(51)
    expect(within(table).getByRole('row', { name: /A\/100\.txt/ })).toHaveTextContent('Umbenannt in neu100.txt')
    await userEvent.click(screen.getByRole('button', { name: 'Ältere laden' }))
    expect(await within(table).findByRole('row', { name: /A\/31\.txt/ })).toBeInTheDocument()
    expect(within(table).getAllByRole('row')).toHaveLength(71)
    expect(screen.queryByRole('button', { name: 'Ältere laden' })).not.toBeInTheDocument()
  })
})
