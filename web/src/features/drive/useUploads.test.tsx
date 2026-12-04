import { MockVaultApi } from '../../api/mock/MockVaultApi'
import { act, renderHook, waitFor } from '@testing-library/react'
import type { ReactNode } from 'react'
import { describe, expect, it, vi } from 'vitest'
import { MockAdminApi } from '../../api/mock/MockAdminApi'
import { MockAuthApi } from '../../api/mock/MockAuthApi'
import { MockDriveApi } from '../../api/mock/MockDriveApi'
import { ApiError, NetworkError } from '../../api/types'
import { ApiProvider } from '../../app/ApiProvider'
import { useUploads, type ReplaceChoice } from './useUploads'

function folderFile(relativePath: string): File {
  const file = new File(['x'], relativePath.split('/').pop()!)
  Object.defineProperty(file, 'webkitRelativePath', { value: relativePath })
  return file
}

function setup(choice: ReplaceChoice = 'skip') {
  const drive = new MockDriveApi()
  const ask = vi.fn().mockResolvedValue({ choice, forAll: false })
  const wrapper = ({ children }: { children: ReactNode }) => <ApiProvider apis={{ drive, admin: new MockAdminApi(), auth: new MockAuthApi(drive), vault: new MockVaultApi() }}>{children}</ApiProvider>
  const { result } = renderHook(() => useUploads(vi.fn(), ask, [0, 0]), { wrapper })
  return { drive, result, ask }
}

const names = async (drive: MockDriveApi) => (await drive.listFolder('')).map((e) => e.name).filter((n) => n.startsWith('Notizen'))

describe('useUploads', () => {
  it('creates folders of a folder upload, also when they already exist', async () => {
    const { drive, result } = setup()
    await act(() => result.current.start([folderFile('Fotos/Ferien/a.jpg')], ''))
    expect((await drive.listFolder('Fotos/Ferien')).map((e) => e.name)).toEqual(['a.jpg'])
    expect(result.current.items[0]!.status).toBe('done')
  })

  it('fails when a file blocks the folder name', async () => {
    const { result } = setup()
    await act(() => result.current.start([folderFile('Notizen.txt/b.txt')], ''))
    expect(result.current.items[0]!.status).toBe('failed')
  })

  it('says why an upload failed', async () => {
    const { drive, result } = setup()
    vi.spyOn(drive, 'upload').mockRejectedValue(new ApiError('maintenance', 'Wartung'))
    await act(() => result.current.start([folderFile('neu.txt')], ''))
    expect(result.current.items[0]).toMatchObject({ status: 'failed', error: 'Wartung, bitte später erneut versuchen' })
  })

  it('cancels a running upload and one still waiting', async () => {
    const { drive, result } = setup()
    const upload = vi.spyOn(drive, 'upload').mockImplementation(
      (_parent, _file, _progress, _ifMatch, signal) => new Promise((_, reject) => signal!.addEventListener('abort', () => reject(signal!.reason))),
    )
    let finished: Promise<void> = Promise.resolve()
    act(() => {
      finished = result.current.start([folderFile('a.txt'), folderFile('b.txt')], '')
    })
    await waitFor(() => expect(upload).toHaveBeenCalledTimes(1))
    const [a, b] = result.current.items
    act(() => {
      result.current.cancel(b!.id)
      result.current.cancel(a!.id)
    })
    await act(() => finished)
    expect(result.current.items.map((i) => i.status)).toEqual(['canceled', 'canceled'])
    expect(upload).toHaveBeenCalledTimes(1)
  })

  it('refuses a file over the server limit without uploading it', async () => {
    const { drive, result } = setup()
    const upload = vi.spyOn(drive, 'upload')
    await act(() => result.current.start([folderFile('gross.bin')], '', 0))
    expect(result.current.items[0]).toMatchObject({ status: 'failed', error: 'Zu gross, höchstens 0 Byte' })
    expect(upload).not.toHaveBeenCalled()
  })

  it('replaces an existing file with its rev after asking', async () => {
    const { drive, result, ask } = setup('replace')
    const before = (await drive.listFolder('')).find((e) => e.name === 'Notizen.txt')!
    await act(() => result.current.start([folderFile('Notizen.txt')], ''))
    expect(ask).toHaveBeenCalledWith('Notizen.txt')
    const after = (await drive.listFolder('')).find((e) => e.name === 'Notizen.txt')!
    expect(after.id).toBe(before.id)
    expect(after.rev).not.toBe(before.rev)
    expect(result.current.items[0]!.status).toBe('done')
  })

  it('keeps both under a free name', async () => {
    const { drive, result } = setup('keep')
    await act(() => result.current.start([folderFile('Notizen.txt')], ''))
    expect(await names(drive)).toEqual(['Notizen (2).txt', 'Notizen.txt'].sort())
  })

  it('skips the file and drops it from the list', async () => {
    const { drive, result } = setup('skip')
    await act(() => result.current.start([folderFile('Notizen.txt')], ''))
    expect(await names(drive)).toEqual(['Notizen.txt'])
    expect(result.current.items).toEqual([])
  })

  it('retries a dropped connection on its own', async () => {
    const { drive, result } = setup()
    const upload = vi.spyOn(drive, 'upload').mockRejectedValueOnce(new NetworkError())
    await act(() => result.current.start([folderFile('neu.txt')], ''))
    expect(upload).toHaveBeenCalledTimes(2)
    expect(result.current.items[0]).toMatchObject({ status: 'done', retry: undefined })
  })

  it('offers a manual retry once the automatic ones are used up', async () => {
    const { drive, result } = setup()
    const upload = vi.spyOn(drive, 'upload').mockRejectedValueOnce(new NetworkError()).mockRejectedValueOnce(new NetworkError()).mockRejectedValueOnce(new NetworkError())
    await act(() => result.current.start([folderFile('neu.txt')], ''))
    expect(result.current.items[0]).toMatchObject({ status: 'failed', error: 'Keine Verbindung zum Server', retriable: true })
    await act(() => result.current.retry([result.current.items[0]!.id]))
    expect(upload).toHaveBeenCalledTimes(4)
    expect(result.current.items[0]!.status).toBe('done')
    expect(await drive.listFolder('')).toContainEqual(expect.objectContaining({ name: 'neu.txt' }))
  })

  it('counts a retry as done when the first attempt had arrived', async () => {
    const { drive, result } = setup()
    const real = drive.upload.bind(drive)
    vi.spyOn(drive, 'upload').mockImplementationOnce(async (...args) => {
      await real(...args)
      throw new NetworkError()
    })
    await act(() => result.current.start([folderFile('neu.txt')], ''))
    expect(result.current.items[0]!.status).toBe('done')
    expect((await drive.listFolder('')).filter((e) => e.name.startsWith('neu'))).toHaveLength(1)
  })

  it('skips a file that is already there unchanged, without asking', async () => {
    const { drive, result, ask } = setup('replace')
    const file = folderFile('gleich.txt')
    await drive.upload('', file)
    const upload = vi.spyOn(drive, 'upload')
    await act(() => result.current.start([file], ''))
    expect(ask).not.toHaveBeenCalled()
    expect(upload).not.toHaveBeenCalled()
    expect(result.current.items[0]).toMatchObject({ status: 'done', unchanged: true })
  })

  it('asks once when the choice is taken for all files', async () => {
    const { drive, result, ask } = setup()
    ask.mockResolvedValue({ choice: 'keep', forAll: true })
    await drive.upload('', new File(['alt'], 'a.txt'))
    await drive.upload('', new File(['alt'], 'b.txt'))
    await act(() => result.current.start([folderFile('a.txt'), folderFile('b.txt')], ''))
    expect(ask).toHaveBeenCalledTimes(1)
    expect((await drive.listFolder('')).map((e) => e.name)).toEqual(expect.arrayContaining(['a (2).txt', 'b (2).txt']))
  })

  it('refuses Google Drive shortcuts without uploading them', async () => {
    const { drive, result } = setup()
    const upload = vi.spyOn(drive, 'upload')
    await act(() => result.current.start([folderFile('Plan.gsheet')], ''))
    expect(result.current.items[0]).toMatchObject({ status: 'failed', error: expect.stringContaining('Google-Verknüpfung') })
    expect(result.current.items[0]!.retriable).toBeUndefined()
    expect(upload).not.toHaveBeenCalled()
  })

  it('names an unreadable file and does not retry it', async () => {
    const { drive, result } = setup()
    const upload = vi.spyOn(drive, 'upload')
    const file = folderFile('weg.txt')
    vi.spyOn(file, 'slice').mockReturnValue({ arrayBuffer: () => Promise.reject(new DOMException('x', 'NotReadableError')) } as unknown as Blob)
    await act(() => result.current.start([file], ''))
    expect(result.current.items[0]).toMatchObject({ status: 'failed', error: 'Datei kann nicht gelesen werden', retriable: false })
    expect(upload).not.toHaveBeenCalled()
  })
})
