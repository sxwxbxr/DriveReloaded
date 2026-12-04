import { describe, expect, it } from 'vitest'
import type { DriveEntry } from '../../api/types'
import { EMPTY_SELECTION, nextSelection } from './selection'

const entries = ['a', 'b', 'c', 'd'].map((id): DriveEntry => ({ id, name: id, path: id, isDir: false, size: 0, modified: 0 }))
const ids = (s: { ids: ReadonlySet<string> }) => [...s.ids].sort()

describe('nextSelection', () => {
  it('replaces, toggles and extends to a range', () => {
    const one = nextSelection(entries, EMPTY_SELECTION, 'b', 'single')
    expect(ids(one)).toEqual(['b'])
    const two = nextSelection(entries, one, 'd', 'toggle')
    expect(ids(two)).toEqual(['b', 'd'])
    expect(ids(nextSelection(entries, two, 'd', 'toggle'))).toEqual(['b'])
    expect(ids(nextSelection(entries, one, 'd', 'range'))).toEqual(['b', 'c', 'd'])
    expect(ids(nextSelection(entries, one, 'a', 'range'))).toEqual(['a', 'b'])
  })

  it('starts a range at the click without an anchor', () => {
    expect(ids(nextSelection(entries, EMPTY_SELECTION, 'c', 'range'))).toEqual(['c'])
  })
})
