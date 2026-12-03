import { afterEach, describe, expect, it } from 'vitest'
import { applyTheme, saveTheme, storedTheme } from './theme'

afterEach(() => {
  localStorage.clear()
  delete document.documentElement.dataset.theme
})

describe('theme', () => {
  it('follows the system until something is chosen', () => {
    expect(storedTheme()).toBe('system')
    localStorage.setItem('theme', 'blau')
    expect(storedTheme()).toBe('system')
  })

  it('stores a choice and sets it on the root element', () => {
    saveTheme('dark')
    expect(storedTheme()).toBe('dark')
    expect(document.documentElement.dataset.theme).toBe('dark')
  })

  it('removes choice and attribute when going back to system', () => {
    saveTheme('light')
    saveTheme('system')
    expect(localStorage.getItem('theme')).toBeNull()
    expect(document.documentElement.dataset.theme).toBeUndefined()
    applyTheme('dark')
    expect(document.documentElement.dataset.theme).toBe('dark')
  })
})
