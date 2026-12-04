import { describe, expect, it } from 'vitest'
import { MockAdminApi } from './MockAdminApi'

describe('MockAdminApi', () => {
  it('switches maintenance on and off', async () => {
    const api = new MockAdminApi()
    await api.runAction('maintenance_on')
    expect((await api.status()).maintenance).toBe(true)
    await api.runAction('maintenance_off')
    expect((await api.status()).maintenance).toBe(false)
  })

  it('ends a session and rejects unknown ones', async () => {
    const api = new MockAdminApi()
    await api.endSession('s2')
    expect((await api.sessions()).map((s) => s.id)).not.toContain('s2')
    await expect(api.endSession('s2')).rejects.toMatchObject({ code: 'not_found' })
  })

  it('creates and revokes invites and checks the validity', async () => {
    const api = new MockAdminApi(() => 1000)
    const created = await api.createInvite({ name: 'Mia', user: null, quotaBytes: null, validHours: 24 })
    expect(created).toMatchObject({ name: 'Mia', expiresAt: 1000 + 86_400 })
    expect(created.url).toContain(created.id)
    expect(await api.invites()).toHaveLength(1)
    await api.revokeInvite(created.id)
    expect(await api.invites()).toEqual([])
    await expect(api.createInvite({ name: null, user: 'Niemand', quotaBytes: null, validHours: 24 })).rejects.toMatchObject({ code: 'not_found' })
    await expect(api.createInvite({ name: null, user: null, quotaBytes: null, validHours: 721 })).rejects.toMatchObject({ code: 'invalid_input' })
  })

  it('returns errors for the requested window', async () => {
    const api = new MockAdminApi()
    expect((await api.errors('7d')).window).toBe('7d')
  })
})
