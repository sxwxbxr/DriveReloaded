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
      .mockResolvedValueOnce(json({ id: 'u1', name: 'Seya', is_admin: true, used_bytes: 1, quota_bytes: null }))
    vi.stubGlobal('fetch', fetchMock)
    expect(await new HttpAuthApi().login()).toMatchObject({ name: 'Seya', isAdmin: true })
    expect(fetchMock.mock.calls.map((c) => c[0])).toEqual(['/api/auth/login/start', '/api/auth/login/finish'])
    expect(JSON.parse(fetchMock.mock.calls[1]![1].body)).toEqual({ credential: { id: 'c1', type: 'public-key' } })
  })

  it('adds a passkey to an existing account without sending a name', async () => {
    vi.stubGlobal('PublicKeyCredential', FakeCredential)
    vi.stubGlobal('navigator', { credentials: { create: vi.fn().mockResolvedValue(new FakeCredential()) } })
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(json({ name: 'Seya', expires_at: 9, existing_account: true }))
      .mockResolvedValueOnce(json({ options: { challenge: 'abc' } }))
      .mockResolvedValueOnce(json({ id: 'u1', name: 'Seya', is_admin: true, used_bytes: 1, quota_bytes: null }))
    vi.stubGlobal('fetch', fetchMock)
    const api = new HttpAuthApi()
    expect(await api.invite('t')).toEqual({ name: 'Seya', expiresAt: 9, existingAccount: true })
    await api.acceptInvite('t', null)
    expect(fetchMock.mock.calls[1]![0]).toBe('/api/invites/t/register/start')
    expect(JSON.parse(fetchMock.mock.calls[1]![1].body)).toEqual({})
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

  it('creates a token and keeps the secret apart from the token', async () => {
    const fetchMock = vi.fn().mockResolvedValue(
      json({ id: 't1', name: 'Claude', scope: 'read', kind: 'mcp', created_at: 10, last_used_at: null, secret: 's3cret' }),
    )
    vi.stubGlobal('fetch', fetchMock)
    const created = await new HttpAuthApi().createToken({ name: 'Claude', kind: 'mcp', scope: 'read' })
    expect(created).toEqual({
      token: { id: 't1', name: 'Claude', kind: 'mcp', scope: 'read', createdAt: 10, lastUsedAt: null, expiresAt: null },
      secret: 's3cret',
    })
    expect(fetchMock.mock.calls[0]![0]).toBe('/api/tokens')
    expect(JSON.parse(fetchMock.mock.calls[0]![1].body)).toEqual({ name: 'Claude', kind: 'mcp', scope: 'read' })
  })

  it('sends the consent with the decision and returns the redirect', async () => {
    const fetchMock = vi.fn().mockResolvedValue(json({ redirect: 'https://claude.ai/cb?code=x&state=s' }))
    vi.stubGlobal('fetch', fetchMock)
    const request = { client_id: 'c', redirect_uri: 'https://claude.ai/cb', code_challenge: 'h', code_challenge_method: 'S256' as const, scope: 'read' as const, state: 's', client_name: 'Claude' }
    expect(await new HttpAuthApi().consent(request, false)).toBe('https://claude.ai/cb?code=x&state=s')
    expect(fetchMock.mock.calls[0]![0]).toBe('/api/oauth/consent')
    expect(JSON.parse(fetchMock.mock.calls[0]![1].body)).toEqual({ ...request, approve: false })
  })

  it('reads the expiry of OAuth tokens', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(json([{ id: 't2', name: 'Claude', scope: 'read', kind: 'mcp', created_at: 1, expires_at: 3601 }])))
    expect((await new HttpAuthApi().tokens())[0]).toMatchObject({ expiresAt: 3601, lastUsedAt: null })
  })

  it('signs in again when adding a passkey needs a fresh session, then retries once', async () => {
    vi.stubGlobal('PublicKeyCredential', FakeCredential)
    vi.stubGlobal('navigator', {
      credentials: { get: vi.fn().mockResolvedValue(new FakeCredential()), create: vi.fn().mockResolvedValue(new FakeCredential()) },
    })
    const reauth = new Response(JSON.stringify({ error: { code: 'reauth_required', message: 'zu alt' } }), {
      status: 403,
      headers: { 'Content-Type': 'application/json' },
    })
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(reauth)
      .mockResolvedValueOnce(json({ options: {} }))
      .mockResolvedValueOnce(json({ id: 'u1', name: 'Seya', is_admin: true, used_bytes: 1, quota_bytes: null }))
      .mockResolvedValueOnce(json({ options: {} }))
      .mockResolvedValueOnce(json({ id: 'p2', name: 'iPhone', created_at: 5 }))
    vi.stubGlobal('fetch', fetchMock)
    expect(await new HttpAuthApi().addPasskey('iPhone')).toEqual({ id: 'p2', name: 'iPhone', createdAt: 5 })
    expect(fetchMock.mock.calls.map((c) => c[0])).toEqual([
      '/api/me/passkeys/register/start',
      '/api/auth/login/start',
      '/api/auth/login/finish',
      '/api/me/passkeys/register/start',
      '/api/me/passkeys/register/finish',
    ])
    expect(JSON.parse(fetchMock.mock.calls[3]![1].body)).toEqual({ name: 'iPhone' })
  })

  it('does not retry other errors when removing a passkey', async () => {
    const fetchMock = vi.fn().mockResolvedValue(
      new Response(JSON.stringify({ error: { code: 'conflict', message: 'letzter' } }), { status: 409, headers: { 'Content-Type': 'application/json' } }),
    )
    vi.stubGlobal('fetch', fetchMock)
    await expect(new HttpAuthApi().removePasskey('p1')).rejects.toMatchObject({ code: 'conflict' })
    expect(fetchMock).toHaveBeenCalledTimes(1)
  })
})
