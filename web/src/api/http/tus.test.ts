import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { NetworkError } from '../types'
import { tusUpload } from './tus'

/** Kleiner tus-Server im Speicher: POST/HEAD/DELETE über fetch, PATCH über XMLHttpRequest. */
function fakeServer() {
  const server = { offset: 0, length: 0, posts: 0, failNextPatch: false, metadata: '', deleted: false, lostAnswer: false }
  vi.stubGlobal(
    'fetch',
    vi.fn(async (_url: string, init: RequestInit) => {
      const headers = init.headers as Record<string, string>
      if (init.method === 'POST') {
        server.posts++
        server.length = Number(headers['Upload-Length'])
        server.metadata = headers['Upload-Metadata']!
        return new Response(null, { status: 201, headers: { Location: '/api/uploads/u1' } })
      }
      if (init.method === 'HEAD') return new Response(null, { status: 200, headers: { 'Upload-Offset': String(server.offset) } })
      if (init.method === 'DELETE') server.deleted = true
      return new Response(null, { status: 204 })
    }),
  )
  class Xhr {
    status = 0
    responseText = ''
    statusText = ''
    headers: Record<string, string> = {}
    upload: { onprogress?: (e: { loaded: number }) => void } = {}
    onload?: () => void
    onerror?: () => void
    open() {}
    abort() {}
    setRequestHeader(name: string, value: string) {
      this.headers[name] = value
    }
    getResponseHeader(name: string) {
      return name === 'Upload-Offset' ? String(server.offset) : null
    }
    send(chunk: Blob) {
      if (server.failNextPatch) {
        server.failNextPatch = false
        return this.onerror?.()
      }
      if (Number(this.headers['Upload-Offset']) !== server.offset) {
        this.status = 409
        this.responseText = JSON.stringify({ error: { code: 'conflict', message: 'offset' } })
        return this.onload?.()
      }
      this.upload.onprogress?.({ loaded: chunk.size })
      server.offset += chunk.size
      if (server.lostAnswer) {
        server.lostAnswer = false
        return this.onerror?.()
      }
      const done = server.offset === server.length
      this.status = done ? 200 : 204
      this.responseText = done ? JSON.stringify({ id: 'e1', name: 'gross.bin', path: 'gross.bin', is_dir: false, size: server.length, modified: 1, rev: 'r1', mime: null }) : ''
      this.onload?.()
    }
  }
  vi.stubGlobal('XMLHttpRequest', Xhr)
  return server
}

const file = () => new File(['0123456789'], 'gross.bin')

describe('tusUpload', () => {
  beforeEach(() => {
    vi.unstubAllGlobals()
    localStorage.clear()
  })
  afterEach(() => vi.unstubAllGlobals())

  it('sends the file in chunks and reports overall progress', async () => {
    const server = fakeServer()
    const progress = vi.fn()
    const entry = await tusUpload('Ordner/gross.bin', file(), progress, 'r0', undefined, 4)
    expect(entry).toMatchObject({ id: 'e1', size: 10 })
    expect(server.metadata).toBe(`path ${btoa('Ordner/gross.bin')},if_match ${btoa('r0')}`)
    expect(progress.mock.calls.map(([p]) => p.loadedBytes)).toEqual([4, 8, 10])
  })

  it('continues where the server stands after a dropped connection', async () => {
    const server = fakeServer()
    const f = file()
    const first = tusUpload('gross.bin', f, undefined, undefined, undefined, 4)
    server.lostAnswer = true // erstes Stück kommt an, die Antwort nicht
    await expect(first).rejects.toBeInstanceOf(NetworkError)
    expect(server.offset).toBe(4)
    expect(await tusUpload('gross.bin', f, undefined, undefined, undefined, 4)).toMatchObject({ id: 'e1' })
    expect(server.posts).toBe(1)
  })

  it('continues after a page reload when the same file is picked again', async () => {
    const server = fakeServer()
    server.lostAnswer = true
    const picked = () => new File(['0123456789'], 'gross.bin', { lastModified: 1_700_000_000_000 })
    await expect(tusUpload('gross.bin', picked(), undefined, undefined, undefined, 4)).rejects.toBeInstanceOf(NetworkError)
    // Nach Neuladen ist es ein neues File-Objekt mit gleichem Inhalt, Namen und Änderungszeit.
    const again = picked()
    const progress = vi.fn()
    expect(await tusUpload('gross.bin', again, progress, undefined, undefined, 4)).toMatchObject({ id: 'e1' })
    expect(server.posts).toBe(1)
    expect(progress.mock.calls[0]![0].loadedBytes).toBe(8)
    expect(localStorage.getItem('drivereloaded.uploads')).toBe('{}')
  })

  it('discards the upload on the server when cancelled', async () => {
    const server = fakeServer()
    const controller = new AbortController()
    server.failNextPatch = true
    await expect(tusUpload('gross.bin', file(), undefined, undefined, controller.signal, 4)).rejects.toBeInstanceOf(NetworkError)
    controller.abort()
    expect(server.deleted).toBe(true)
  })

  it('starts over when the target or if_match changed since the first attempt', async () => {
    const server = fakeServer()
    const f = file()
    server.failNextPatch = true
    await expect(tusUpload('gross.bin', f, undefined, 'r1', undefined, 4)).rejects.toBeInstanceOf(NetworkError)
    expect(await tusUpload('gross.bin', f, undefined, 'r2', undefined, 4)).toMatchObject({ id: 'e1' })
    expect(server.deleted).toBe(true)
    expect(server.posts).toBe(2)
    expect(server.metadata).toContain(`if_match ${btoa('r2')}`)
  })
})
