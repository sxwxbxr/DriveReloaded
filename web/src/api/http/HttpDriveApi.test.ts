import { afterEach, describe, expect, it, vi } from 'vitest'
import { NetworkError } from '../types'
import { HttpDriveApi } from './HttpDriveApi'

function respond(status: number, body?: unknown) {
  const fetchMock = vi.fn().mockResolvedValue(
    new Response(body === undefined ? null : JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } }),
  )
  vi.stubGlobal('fetch', fetchMock)
  return fetchMock
}

afterEach(() => vi.unstubAllGlobals())

describe('HttpDriveApi', () => {
  const api = new HttpDriveApi()

  it('lists a folder and fills id and path for older servers', async () => {
    const fetchMock = respond(200, [{ name: 'a b.pdf', is_dir: false, size: 3, modified: 10 }])
    const [entry] = await api.listFolder('Belege 2026')
    expect(fetchMock.mock.calls[0]![0]).toBe('/api/files?path=Belege+2026')
    expect(entry).toMatchObject({ id: 'Belege 2026/a b.pdf', path: 'Belege 2026/a b.pdf', isDir: false, mime: undefined })
  })

  it('sends rev as if_match and maps the trash entry', async () => {
    const fetchMock = respond(200, { id: 7, path: 'Belege/x.pdf', is_dir: false, deleted_at: 99 })
    const trashed = await api.moveToTrash({ id: 'e1', name: 'x.pdf', path: 'Belege/x.pdf', isDir: false, size: 1, modified: 1, rev: 'r3' })
    expect(fetchMock.mock.calls[0]![0]).toBe('/api/files?path=Belege%2Fx.pdf&if_match=r3')
    expect(fetchMock.mock.calls[0]![1]).toMatchObject({ method: 'DELETE' })
    expect(trashed).toEqual({ id: '7', name: 'x.pdf', path: 'Belege/x.pdf', isDir: false, deletedAt: 99 })
  })

  it('accepts 204 without a trash entry when deleting in a foreign area', async () => {
    respond(204)
    const entry = { id: 'e2', name: 'y.pdf', path: '@Documents/y.pdf', isDir: false, size: 1, modified: 1, rev: 'r1' }
    expect(await api.moveToTrash(entry)).toBeNull()
  })

  it('turns the error body into an ApiError by code', async () => {
    respond(409, { error: { code: 'conflict', message: 'existiert' } })
    await expect(api.createFolder('', 'Belege')).rejects.toMatchObject({ code: 'conflict' })
  })

  it('reports a missing connection as NetworkError and a bare 413 as payload_too_large', async () => {
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new TypeError('Failed to fetch')))
    await expect(api.listRecent()).rejects.toBeInstanceOf(NetworkError)
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('Payload Too Large', { status: 413 })))
    await expect(api.listRecent()).rejects.toMatchObject({ code: 'payload_too_large' })
  })

  it('treats a body without error code as internal', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response('<html>502</html>', { status: 502 })))
    await expect(api.listRecent()).rejects.toMatchObject({ code: 'internal' })
  })

  it('drops search hits without a path instead of guessing the root', async () => {
    respond(200, [{ name: 'a.pdf', is_dir: false, size: 1, modified: 1 }, { name: 'b.pdf', path: 'X/b.pdf', is_dir: false, size: 1, modified: 1 }])
    expect((await api.search('pdf')).map((e) => e.path)).toEqual(['X/b.pdf'])
  })

  it('loads every page of photos and keeps the day they were taken', async () => {
    const wire = (i: number) => ({ entry: { name: `${i}.jpg`, path: `F/${i}.jpg`, is_dir: false, size: 1, modified: 1 }, taken_on: '2026-08-14' })
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(Response.json(Array.from({ length: 1000 }, (_, i) => wire(i))))
      .mockResolvedValueOnce(Response.json([wire(1000)]))
    vi.stubGlobal('fetch', fetchMock)
    const photos = await api.listPhotos()
    expect(photos).toHaveLength(1001)
    expect(photos[1000]).toMatchObject({ path: 'F/1000.jpg', takenOn: '2026-08-14' })
    expect(fetchMock.mock.calls.map((c) => c[0])).toEqual(['/api/photos?offset=0&limit=1000', '/api/photos?offset=1000&limit=1000'])
  })

  it('keeps the snippet of content hits and drops hits without a path', async () => {
    const fetchMock = respond(200, [
      { entry: { name: 'a.pdf', is_dir: false, size: 1, modified: 1 }, snippet: 'x' },
      { entry: { name: 'b.pdf', path: 'X/b.pdf', is_dir: false, size: 1, modified: 1 }, snippet: 'mit «Velo»' },
    ])
    expect(await api.searchContent('velo')).toMatchObject([{ path: 'X/b.pdf', snippet: 'mit «Velo»' }])
    expect(fetchMock.mock.calls[0]![0]).toBe('/api/search/content?q=velo')
  })

  it('reports a missing client release as null and other errors as errors', async () => {
    const fetchMock = respond(404, { error: { code: 'not_found', message: 'kein Release' } })
    expect(await api.latestClient('macos-aarch64')).toBeNull()
    expect(fetchMock.mock.calls[0]![0]).toBe('/api/client/latest?platform=macos-aarch64')
    respond(500, { error: { code: 'internal', message: 'kaputt' } })
    await expect(api.latestClient('windows-x86_64')).rejects.toMatchObject({ code: 'internal' })
  })

  it('shows libraries as folders without a modification time', async () => {
    const fetchMock = respond(200, [{ id: 'l1', name: 'Documents', path: '@Documents', permission: 'read' }])
    expect(await api.listLibraries()).toEqual([{ id: 'l1', name: 'Documents', path: '@Documents', isDir: true, size: 0, modified: 0 }])
    expect(fetchMock.mock.calls[0]![0]).toBe('/api/libraries')
  })

  it('pages activity by id and keeps only known fields', async () => {
    const fetchMock = respond(200, [{ id: 9, at: 5, user: 'seya', via: 'mcp', client_id: 't1', action: 'share', path: 'Fotos', to: 'Mia' }])
    expect(await api.listActivity(10)).toEqual([{ id: 9, at: 5, user: 'seya', via: 'mcp', action: 'share', path: 'Fotos', to: 'Mia' }])
    expect(fetchMock.mock.calls[0]![0]).toBe('/api/activity?before=10&limit=50')
  })

  it('maps versions and labels them by id', async () => {
    let fetchMock = respond(200, [{ id: 4, size: 9, created_at: 50, label: null, keep: false }])
    expect(await api.listVersions({ id: 'e', name: 'a.txt', path: 'X/a.txt', isDir: false, size: 1, modified: 1 })).toEqual([{ id: 4, size: 9, createdAt: 50, label: null }])
    expect(fetchMock.mock.calls[0]![0]).toBe('/api/versions?path=X%2Fa.txt')
    fetchMock = respond(200, { id: 4, size: 9, created_at: 50, label: 'Entwurf', keep: false })
    expect((await api.labelVersion(4, 'Entwurf')).label).toBe('Entwurf')
    expect(fetchMock.mock.calls[0]![0]).toBe('/api/versions/4')
    expect(fetchMock.mock.calls[0]![1]).toMatchObject({ method: 'PATCH', body: JSON.stringify({ label: 'Entwurf' }) })
  })

  it('builds thumbnail addresses only for types the server renders', () => {
    const photo = { id: 'p', name: 'a b.jpg', path: 'Fotos/a b.jpg', isDir: false, size: 1, modified: 1, rev: 'r7', mime: 'image/jpeg' }
    expect(api.thumbnailUrl(photo, 256)).toBe('/api/files/thumbnail?path=Fotos%2Fa+b.jpg&size=256&rev=r7')
    expect(api.thumbnailUrl({ ...photo, mime: 'image/heic' }, 256)).toBeNull()
    expect(api.thumbnailUrl({ ...photo, vault: true }, 256)).toBeNull()
    expect(api.thumbnailUrl({ ...photo, mime: 'application/pdf' }, 1024)).toBeNull()
  })

  it('maps /me', async () => {
    respond(200, { id: 'u1', name: 'seya', display_name: 'Seya W.', is_admin: true, used_bytes: 5, quota_bytes: null })
    expect(await api.me()).toEqual({ name: 'seya', displayName: 'Seya W.', isAdmin: true, usedBytes: 5, quotaBytes: null })
    const fetchMock = respond(200, { id: 'u1', name: 'seya', display_name: null, is_admin: true, used_bytes: 5, quota_bytes: null })
    expect((await api.setDisplayName('')).displayName).toBeNull()
    expect(fetchMock.mock.calls[0]![1]).toMatchObject({ method: 'PATCH', body: JSON.stringify({ display_name: '' }) })
  })

  it('uploads with progress and accepts the 204 of today', async () => {
    class FakeXhr {
      static last: FakeXhr
      status = 204
      responseText = ''
      statusText = ''
      url = ''
      upload: { onprogress?: (e: { loaded: number; total: number }) => void } = {}
      onload?: () => void
      onerror?: () => void
      constructor() {
        FakeXhr.last = this
      }
      open(_method: string, url: string) {
        this.url = url
      }
      setRequestHeader() {}
      send() {
        this.upload.onprogress?.({ loaded: 2, total: 4 })
        this.onload?.()
      }
    }
    vi.stubGlobal('XMLHttpRequest', FakeXhr)
    const progress = vi.fn()
    const entry = await api.upload('Belege', new File(['abcd'], 'Scan.pdf', { type: 'application/pdf' }), progress)
    expect(FakeXhr.last.url).toBe('/api/files?path=Belege%2FScan.pdf')
    expect(progress).toHaveBeenCalledWith({ loadedBytes: 2, totalBytes: 4 })
    expect(entry).toMatchObject({ path: 'Belege/Scan.pdf', size: 4, mime: 'application/pdf' })
  })

  it('downloads folders as ZIP', () => {
    const folder = { id: 'f', name: 'Belege', path: 'A/Belege', isDir: true, size: 0, modified: 0 }
    expect(api.contentUrl(folder)).toBe('/api/files/zip?path=A%2FBelege')
    expect(api.contentUrl({ ...folder, name: 'x.pdf', path: 'x.pdf', isDir: false })).toBe('/api/files/content?path=x.pdf')
  })

  it('rejects instead of hanging on an unreadable upload answer', async () => {
    class BrokenXhr {
      status = 200
      responseText = '<html>'
      statusText = ''
      upload = {}
      onload?: () => void
      open() {}
      setRequestHeader() {}
      send() {
        this.onload?.()
      }
    }
    vi.stubGlobal('XMLHttpRequest', BrokenXhr)
    await expect(api.upload('', new File(['a'], 'a.txt'))).rejects.toMatchObject({ code: 'internal' })
  })
})
