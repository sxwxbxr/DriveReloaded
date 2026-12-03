import { describe, expect, it } from 'vitest'
import { placeMenu } from './menuPosition'

const viewport = { width: 1000, height: 800 }
const menu = { width: 220, height: 300 }

describe('placeMenu', () => {
  it('opens at the pointer when there is room', () => {
    expect(placeMenu({ x: 100, y: 120 }, menu, viewport)).toEqual({ x: 100, y: 120 })
  })

  it('stays inside the viewport near the right and bottom edge', () => {
    expect(placeMenu({ x: 990, y: 790 }, menu, viewport)).toEqual({ x: 772, y: 492 })
  })

  it('never goes past the top left corner', () => {
    expect(placeMenu({ x: -20, y: 2 }, menu, viewport)).toEqual({ x: 8, y: 8 })
  })
})
