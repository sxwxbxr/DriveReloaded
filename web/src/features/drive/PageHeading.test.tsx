import { render, screen, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { describe, expect, it } from 'vitest'
import { PageHeading } from './PageHeading'

const trail = (folder: string) => {
  render(
    <MemoryRouter>
      <PageHeading title="Meine Ablage" folder={folder} />
    </MemoryRouter>,
  )
  const nav = screen.getByRole('navigation', { name: 'Pfad' })
  return { links: within(nav).getAllByRole('link').map((a) => [a.textContent, a.getAttribute('href')]), heading: within(nav).getByRole('heading').textContent }
}

describe('PageHeading', () => {
  it('hides the owner segment of shared paths', () => {
    expect(trail('~mia/Ferien/Tag 1')).toEqual({
      links: [['Geteilt', '/geteilt'], ['Ferien', '/ablage/~mia/Ferien']],
      heading: 'Tag 1',
    })
  })

  it('starts the own drive at its title', () => {
    expect(trail('Belege/2026')).toEqual({ links: [['Meine Ablage', '/ablage'], ['Belege', '/ablage/Belege']], heading: '2026' })
  })
})
