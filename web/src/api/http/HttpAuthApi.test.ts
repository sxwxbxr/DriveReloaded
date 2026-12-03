import { afterEach, describe, expect, it, vi } from 'vitest'
import { HttpAuthApi } from './HttpAuthApi'

const json = (body: unknown) => new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } })

afterEach(() => vi.unstubAllGlobals())

class FakeCredential {
  toJSON() {
    return { id: 'c1', type: 'public-key' }
  }
  static parseRequestOptionsFromJSON = vi.fn((o: unknown) => o)
  static parseCreationOptionsFromJSON = vi.fn((o: unknown) => o)
}

describe('HttpAuthApi', () => {
  it('runs the passkey login and returns the account', async () => {
    vi.stubGlobal('PublicKeyCredential', FakeCredential)
    vi.stubGlobal('navigator', { credentials: { get: vi.fn().mockResolvedValue(new FakeCredential()) } })
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(json({ options: { challenge: 'abc' } }))
      .mockResolvedValueOnce(new Response(null, { status: 204 }))
      .mockResolvedValueOnce(json({ name: 'Seya', is_admin: true, used_bytes: 1, quota_bytes: null }))
    vi.stubGlobal('fetch', fetchMock)
    expect(await new HttpAuthApi().login()).toMatchObject({ name: 'Seya', isAdmin: true })
    expect(fetchMock.mock.calls.map((c) => c[0])).toEqual(['/api/auth/login/start', '/api/auth/login/finish', '/api/me'])
    expect(JSON.parse(fetchMock.mock.calls[1]![1].body)).toEqual({ credential: { id: 'c1', type: 'public-key' } })
  })

  it('treats a cancelled passkey prompt as unauthorized', async () => {
    vi.stubGlobal('PublicKeyCredential', FakeCredential)
    vi.stubGlobal('navigator', { credentials: { get: vi.fn().mockRejectedValue(new DOMException('abgebrochen', 'NotAllowedError')) } })
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(json({ options: {} })))
    await expect(new HttpAuthApi().login()).rejects.toMatchObject({ code: 'unauthorized' })
  })

  it('reports browsers without passkey support as unauthorized', async () => {
    vi.stubGlobal('PublicKeyCredential', undefined)
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(json({ options: {} })))
    await expect(new HttpAuthApi().login()).rejects.toMatchObject({ code: 'unauthorized' })
  })

  it('checks the parser the registration needs', async () => {
    vi.stubGlobal('PublicKeyCredential', { parseRequestOptionsFromJSON: vi.fn() })
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(json({ options: {} })))
    await expect(new HttpAuthApi().acceptInvite('t', 'Mia')).rejects.toMatchObject({ code: 'unauthorized' })
  })
})
