import { describe, expect, it } from 'vitest'
import { formatBytes, formatModified, formatPercent } from './format'

describe('formatBytes', () => {
  it('uses binary units with one decimal place', () => {
    expect(formatBytes(0)).toBe('0 Byte')
    expect(formatBytes(4096)).toBe('4 KB')
    expect(formatBytes(1.2 * 1024 ** 2)).toBe('1,2 MB')
    expect(formatBytes(840 * 1024)).toBe('840 KB')
    expect(formatBytes(2.5 * 1024 ** 4)).toBe('2,5 TB')
  })
})

describe('formatModified', () => {
  const now = new Date(2026, 11, 3, 15, 0)
  const at = (y: number, m: number, d: number, h = 12) => new Date(y, m, d, h).getTime() / 1000

  it('names today and yesterday', () => {
    expect(formatModified(at(2026, 11, 3, 0), now)).toBe('Heute')
    expect(formatModified(at(2026, 11, 2, 23), now)).toBe('Gestern')
  })

  it('shows day and month, and the year only for older entries', () => {
    expect(formatModified(at(2026, 10, 28), now)).toBe('28. Nov.')
    expect(formatModified(at(2025, 9, 2), now)).toBe('2. Okt. 2025')
  })
})

describe('formatPercent', () => {
  it('rounds and guards against zero', () => {
    expect(formatPercent(3.1, 9.1)).toBe('34 %')
    expect(formatPercent(1, 0)).toBe('0 %')
  })
})
