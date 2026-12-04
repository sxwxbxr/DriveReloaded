import { afterEach, describe, expect, it, vi } from 'vitest'
import { HttpVaultApi } from './HttpVaultApi'

const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })
const wireVault = { id: 'v1', name: 'Privat', created_at: 1, directory_rev: 'd2', used_bytes: 3, blobs: 1, trash_bytes: 0 }

afterEach(() => vi.unstubAllGlobals())

describe('HttpVaultApi', () => {
  it('sends wrappings as base64 and reads them back as bytes', async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(json(wireVault, 201))
      .mockResolvedValueOnce(json([{ id: 'w1', kind: 'passkey', label: null, data: 'AP8=', created_at: 1 }]))
    vi.stubGlobal('fetch', fetchMock)
    const api = new HttpVaultApi()
    expect(await api.createVault('Privat', [{ kind: 'passkey', data: new Uint8Array([0, 255]) }])).toMatchObject({ directoryRev: 'd2', trashBytes: 0 })
    expect(JSON.parse(fetchMock.mock.calls[0]![1].body)).toEqual({ name: 'Privat', wrappings: [{ kind: 'passkey', label: null, data: 'AP8=' }] })
    expect((await api.listWrappings('v1'))[0]!.data).toEqual(new Uint8Array([0, 255]))
  })

  it('reads the directory with its rev and writes it with if_match', async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(new Response(null, { status: 404 }))
      .mockResolvedValueOnce(new Response(new Uint8Array([1, 2]), { status: 200, headers: { ETag: '"d2"' } }))
      .mockResolvedValueOnce(json({ error: { code: 'precondition_failed', message: 'geändert' } }, 412))
    vi.stubGlobal('fetch', fetchMock)
    const api = new HttpVaultApi()
    expect(await api.getDirectory('v1')).toBeNull()
    expect(await api.getDirectory('v1', 'd2')).toEqual({ data: new Uint8Array([1, 2]), rev: 'd2' })
    expect(fetchMock.mock.calls[1]![0]).toBe('/api/vaults/v1/directory?rev=d2')
    await expect(api.putDirectory('v1', new Uint8Array([3]), 'd2')).rejects.toMatchObject({ code: 'precondition_failed' })
    expect(fetchMock.mock.calls[2]![0]).toBe('/api/vaults/v1/directory?if_match=d2')
    expect(fetchMock.mock.calls[2]![1].headers).toEqual({ 'Content-Type': 'application/octet-stream' })
  })

  it('maps blob errors by code', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(json({ error: { code: 'vault_locked', message: 'gesperrt' } }, 403)))
    await expect(new HttpVaultApi().getBlob('v1', 'abcdefghijklmnop')).rejects.toMatchObject({ code: 'vault_locked' })
  })
})
