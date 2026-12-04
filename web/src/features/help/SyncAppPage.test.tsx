import { screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { renderApp } from '../../test/renderApp'

describe('Anleitung Sync-App', () => {
  it('offers the download where a release exists and a notice where not', async () => {
    renderApp('/hilfe/computer')
    const windows = await screen.findByRole('link', { name: 'App für Windows herunterladen' })
    expect(windows).toHaveAttribute('href', '/api/client/download/DriveReloaded-Setup-0.4.0.exe')
    expect(await screen.findByText('App für Mac mit Apple-Chip (M1 und neuer): noch nicht verfügbar.')).toBeInTheDocument()
    expect(screen.getByRole('img', { name: /Einstellungen der App unter Windows/ })).toBeInTheDocument()
  })
})
