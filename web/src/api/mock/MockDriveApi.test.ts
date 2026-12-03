import { beforeEach, describe, expect, it } from 'vitest'
import { MockDriveApi } from './MockDriveApi'

const NOW = 1_796_300_000

describe('MockDriveApi', () => {
  let api: MockDriveApi
  const byName = async (folder: string, name: string) => (await api.listFolder(folder)).find((e) => e.name === name)!

  beforeEach(() => {
    api = new MockDriveApi({ now: () => NOW })
  })

  it('lists folders first, then files by name', async () => {
    const names = (await api.listFolder('')).map((e) => e.name)
    expect(names.slice(0, 4)).toEqual(['Belege', 'Fotos', 'Projekte', 'Steuern 2026'])
    expect(names).toContain('Notizen.txt')
  })

  it('fails for a missing folder', async () => {
    await expect(api.listFolder('Gibt es nicht')).rejects.toMatchObject({ code: 'not_found' })
  })

  it('rejects duplicate and invalid folder names', async () => {
    await expect(api.createFolder('', 'belege')).rejects.toMatchObject({ code: 'conflict' })
    await expect(api.createFolder('', 'a/b')).rejects.toMatchObject({ code: 'invalid_input' })
    expect((await api.createFolder('Belege', 'Archiv')).path).toBe('Belege/Archiv')
  })

  it('moves a folder together with its content and keeps the id', async () => {
    const belege = await byName('', 'Belege')
    const moved = await api.move(belege, 'Quittungen')
    expect(moved.id).toBe(belege.id)
    expect(moved.rev).not.toBe(belege.rev)
    expect((await api.listFolder('Quittungen')).map((e) => e.path)).toContain('Quittungen/Quittung Velo.pdf')
  })

  it('refuses changes based on an outdated rev', async () => {
    const notes = await byName('', 'Notizen.txt')
    await api.move(notes, 'Notizen alt.txt')
    await expect(api.moveToTrash(notes)).rejects.toMatchObject({ code: 'precondition_failed' })
  })

  it('moves a folder with content to the trash and restores it', async () => {
    const trashed = await api.moveToTrash(await byName('', 'Fotos'))
    expect(trashed).toMatchObject({ name: 'Fotos', path: 'Fotos', deletedAt: NOW })
    expect(await api.listTrash()).toHaveLength(1)
    await expect(api.listFolder('Fotos')).rejects.toMatchObject({ code: 'not_found' })

    expect(await api.restore(trashed!.id)).toBe('Fotos')
    expect(await api.listTrash()).toHaveLength(0)
    expect(await api.listFolder('Fotos')).toHaveLength(4)
  })

  it('restores under a free name when the old one is taken again', async () => {
    const trashed = await api.moveToTrash(await byName('', 'Notizen.txt'))
    await api.upload('', new File(['x'], 'Notizen.txt'))
    expect(await api.restore(trashed!.id)).toBe('Notizen (2).txt')
  })

  it('reports upload progress and adds the file', async () => {
    const seen: number[] = []
    const entry = await api.upload('Belege', new File(['12345678'], 'Scan.pdf', { type: 'application/pdf' }), (p) =>
      seen.push(p.loadedBytes),
    )
    expect(seen.at(-1)).toBe(8)
    expect(entry).toMatchObject({ path: 'Belege/Scan.pdf', mime: 'application/pdf' })
  })

  it('searches names across folders', async () => {
    const hits = await api.search('velo')
    expect(hits.map((e) => e.path)).toEqual(['Belege/Quittung Velo.pdf'])
    await expect(api.search(' ')).rejects.toMatchObject({ code: 'invalid_input' })
  })

  it('lists recent files newest first without folders', async () => {
    const recent = await api.listRecent()
    expect(recent.every((e) => !e.isDir)).toBe(true)
    expect(recent[0]!.modified).toBeGreaterThanOrEqual(recent[1]!.modified)
  })

  it('serves downloadable placeholder content', async () => {
    const url = api.contentUrl(await byName('', 'Notizen.txt'))
    expect(url).toMatch(/^blob:/)
  })
})
