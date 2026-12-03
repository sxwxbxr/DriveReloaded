import { describe, expect, it } from 'vitest'
import { droppedFiles } from './droppedFiles'

function fileEntry(fullPath: string): FileSystemEntry {
  const name = fullPath.split('/').pop()!
  return { isFile: true, isDirectory: false, fullPath, file: (ok: (f: File) => void) => ok(new File(['x'], name)) } as unknown as FileSystemEntry
}

/** Liefert die Kinder in Häppchen von zwei, wie Chromium es bei grossen Ordnern tut. */
function dirEntry(fullPath: string, children: FileSystemEntry[]): FileSystemEntry {
  return {
    isFile: false,
    isDirectory: true,
    fullPath,
    createReader: () => {
      let rest = children
      return {
        readEntries: (ok: (batch: FileSystemEntry[]) => void) => {
          ok(rest.slice(0, 2))
          rest = rest.slice(2)
        },
      }
    },
  } as unknown as FileSystemEntry
}

function transfer(entries: FileSystemEntry[]): DataTransfer {
  const items = [...entries.map((entry) => ({ kind: 'file', webkitGetAsEntry: () => entry })), { kind: 'string', webkitGetAsEntry: () => null }]
  return { items } as unknown as DataTransfer
}

describe('droppedFiles', () => {
  it('reads nested folders completely and keeps relative paths', async () => {
    const dropped = transfer([
      fileEntry('/Notiz.txt'),
      dirEntry('/Fotos', [fileEntry('/Fotos/a.jpg'), fileEntry('/Fotos/b.jpg'), dirEntry('/Fotos/Ferien', [fileEntry('/Fotos/Ferien/c.jpg')])]),
    ])
    const files = await droppedFiles(dropped)
    expect(files.map((f) => f.webkitRelativePath)).toEqual(['Notiz.txt', 'Fotos/a.jpg', 'Fotos/b.jpg', 'Fotos/Ferien/c.jpg'])
  })

  it('fails when a folder cannot be read', async () => {
    const broken = { isFile: false, isDirectory: true, fullPath: '/X', createReader: () => ({ readEntries: (_: unknown, fail: (e: Error) => void) => fail(new Error('denied')) }) }
    await expect(droppedFiles(transfer([broken as unknown as FileSystemEntry]))).rejects.toThrow('denied')
  })
})
