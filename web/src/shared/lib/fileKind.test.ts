import { describe, expect, it } from 'vitest'
import { fileKind } from './fileKind'

describe('fileKind', () => {
  it('prefers the MIME type', () => {
    expect(fileKind({ isDir: false, name: 'x.bin', mime: 'image/png' })).toBe('image')
    expect(fileKind({ isDir: false, name: 'x', mime: 'application/pdf' })).toBe('pdf')
  })

  it('falls back to the extension', () => {
    expect(fileKind({ isDir: false, name: 'Budget.XLSX' })).toBe('document')
    expect(fileKind({ isDir: false, name: 'Film.mkv' })).toBe('video')
    expect(fileKind({ isDir: false, name: 'README' })).toBe('other')
  })

  it('recognises folders', () => {
    expect(fileKind({ isDir: true, name: 'Fotos.jpg' })).toBe('folder')
  })
})
