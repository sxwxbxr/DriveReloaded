import { afterEach, describe, expect, it, vi } from 'vitest'
import { HttpAdminApi } from './HttpAdminApi'

const json = (status: number, body?: unknown) =>
  new Response(body === undefined ? null : JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

const minimalStatus = {
  uptime_secs: 60,
  maintenance: false,
  disk: { total_bytes: 10, used_bytes: 5, smart_ok: true },
  system: { cpu_percent: 3, ram_used_bytes: 1, ram_total_bytes: 2 },
}

describe('HttpAdminApi', () => {
  it('fills fields an older server leaves out', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(json(200, minimalStatus)))
    const status = await new HttpAdminApi().status()
    expect(status.backup).toEqual({ result: 'never', lastRunAt: null, lastOkAt: null, durationSecs: null, target: null, message: null })
    expect(status.availabilityDaily).toEqual([])
    expect(status.disk.temperatureC).toBeNull()
    expect(status.system.undervoltage).toBe(false)
  })

  it('pages the activity of all users', async () => {
    const fetchMock = vi.fn().mockResolvedValue(json(200, [{ id: 3, at: 1, user: 'mia', via: 'session', client_id: 's', action: 'delete', path: 'x', to: null }]))
    vi.stubGlobal('fetch', fetchMock)
    expect(await new HttpAdminApi().activity(4)).toEqual([{ id: 3, at: 1, user: 'mia', via: 'session', action: 'delete', path: 'x', to: null }])
    expect(fetchMock.mock.calls[0]![0]).toBe('/api/admin/activity?before=4&limit=50')
  })

  it('accepts 202 without a body for actions', async () => {
    const fetchMock = vi.fn().mockResolvedValue(new Response(null, { status: 202 }))
    vi.stubGlobal('fetch', fetchMock)
    await expect(new HttpAdminApi().runAction('backup_start')).resolves.toBeUndefined()
    expect(fetchMock.mock.calls[0]![0]).toBe('/api/admin/actions/backup_start')
  })

  it('addresses library members by encoded user name', async () => {
    const fetchMock = vi.fn().mockResolvedValue(new Response(null, { status: 204 }))
    vi.stubGlobal('fetch', fetchMock)
    await new HttpAdminApi().setMember('l 1', 'Mia/x', 'write')
    expect(fetchMock.mock.calls[0]![0]).toBe('/api/admin/libraries/l%201/members/Mia%2Fx')
    expect(fetchMock.mock.calls[0]![1]).toMatchObject({ method: 'PUT', body: JSON.stringify({ permission: 'write' }) })
  })

  it('waits after a restart until /health comes from the new process', async () => {
    let now = 0
    vi.spyOn(Date, 'now').mockImplementation(() => now)
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(new Response(null, { status: 202 }))
      .mockResolvedValueOnce(json(200, { status: 'ok', version: '1', uptime_secs: 5000 }))
      .mockRejectedValueOnce(new TypeError('Netzwerkfehler'))
      .mockResolvedValueOnce(json(200, { status: 'ok', version: '1', uptime_secs: 1 }))
    vi.stubGlobal('fetch', fetchMock)
    const sleep = async (ms: number) => void (now += ms)
    await new HttpAdminApi(sleep).runAction('restart_service')
    expect(fetchMock).toHaveBeenCalledTimes(4)
  })

  it('gives up when the server stays away', async () => {
    let now = 0
    vi.spyOn(Date, 'now').mockImplementation(() => now)
    vi.stubGlobal('fetch', vi.fn().mockResolvedValueOnce(new Response(null, { status: 202 })).mockRejectedValue(new TypeError('weg')))
    const sleep = async (ms: number) => void (now += ms)
    await expect(new HttpAdminApi(sleep).runAction('restart_service')).rejects.toMatchObject({ code: 'internal' })
  })
})
