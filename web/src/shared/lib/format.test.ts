import { describe, expect, it } from 'vitest'
import { formatBytes, formatDuration, formatModified, formatPercent, formatRate } from './format'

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

  it('names tomorrow and dates further ahead, e.g. for expiry times', () => {
    expect(formatModified(at(2026, 11, 3, 23), now)).toBe('Heute')
    expect(formatModified(at(2026, 11, 4, 0), now)).toBe('Morgen')
    expect(formatModified(at(2026, 11, 4, 23), now)).toBe('Morgen')
    expect(formatModified(at(2026, 11, 6), now)).toBe('6. Dez.')
    expect(formatModified(at(2027, 0, 2), now)).toBe('2. Jan. 2027')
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

describe('formatDuration', () => {
  it('picks the two largest units', () => {
    expect(formatDuration(6 * 86_400 + 4 * 3600)).toBe('6 Tage 4 h')
    expect(formatDuration(86_400)).toBe('1 Tag 0 h')
    expect(formatDuration(3 * 3600 + 12 * 60)).toBe('3 h 12 min')
    expect(formatDuration(59)).toBe('0 min')
  })
})

describe('formatRate', () => {
  it('shows one decimal and a dash without requests', () => {
    expect(formatRate(3, 318)).toBe('0,9 %')
    expect(formatRate(0, 640)).toBe('0,0 %')
    expect(formatRate(0, 0)).toBe('–')
  })
})
