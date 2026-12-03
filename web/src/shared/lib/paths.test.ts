import { describe, expect, it } from 'vitest'
import { freeName, isValidName, joinPath, parentOf, segmentsOf } from './paths'

describe('paths', () => {
  it('joins and splits relative paths', () => {
    expect(joinPath('', 'Belege')).toBe('Belege')
    expect(joinPath('Belege', 'a.pdf')).toBe('Belege/a.pdf')
    expect(parentOf('Belege/a.pdf')).toBe('Belege')
    expect(parentOf('Belege')).toBe('')
    expect(segmentsOf('')).toEqual([])
    expect(segmentsOf('a/b')).toEqual(['a', 'b'])
  })

  it('rejects names the server rejects', () => {
    expect(isValidName('Notizen.txt')).toBe(true)
    for (const bad of ['', '  ', '.', '..', 'a/b', 'a\\b', 'C:x']) expect(isValidName(bad)).toBe(false)
  })

  it('finds a free name before the extension', () => {
    const taken = new Set(['Bericht.pdf', 'Bericht (2).pdf'])
    expect(freeName('Bericht.pdf', (n) => taken.has(n))).toBe('Bericht (3).pdf')
    expect(freeName('Ordner', () => false)).toBe('Ordner')
    expect(freeName('.env', (n) => n === '.env')).toBe('.env (2)')
  })
})
