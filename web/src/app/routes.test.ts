import { describe, expect, it } from 'vitest'
import { folderFromPathname, folderHref, navSectionFromPathname, sectionFromPathname } from './routes'

describe('routes', () => {
  it('round-trips folder paths with special characters', () => {
    const path = 'Steuern 2026/Belege #1'
    expect(folderHref(path)).toBe('/ablage/Steuern%202026/Belege%20%231')
    expect(folderFromPathname(folderHref(path))).toBe(path)
    expect(folderHref('')).toBe('/ablage')
    expect(folderFromPathname('/ablage')).toBe('')
    expect(folderFromPathname('/papierkorb')).toBe('')
  })

  it('finds the section of an address', () => {
    expect(sectionFromPathname('/ablage/Fotos')).toBe('drive')
    expect(sectionFromPathname('/papierkorb')).toBe('trash')
    expect(sectionFromPathname('/ablagerung')).toBeUndefined()
  })

  it('marks libraries and shared folders in the navigation', () => {
    expect(navSectionFromPathname('/ablage/%40Documents/A')).toBe('libraries')
    expect(navSectionFromPathname('/ablage/~mia/Ferien')).toBe('shared')
    expect(navSectionFromPathname('/ablage/Fotos')).toBe('drive')
    expect(navSectionFromPathname('/papierkorb')).toBe('trash')
  })
})
