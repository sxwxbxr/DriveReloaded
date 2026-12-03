import { act, renderHook } from '@testing-library/react'
import type { ReactNode } from 'react'
import { describe, expect, it, vi } from 'vitest'
import { MockAdminApi } from '../../api/mock/MockAdminApi'
import { MockDriveApi } from '../../api/mock/MockDriveApi'
import { ApiProvider } from '../../app/ApiProvider'
import { useUploads } from './useUploads'

function folderFile(relativePath: string): File {
  const file = new File(['x'], relativePath.split('/').pop()!)
  Object.defineProperty(file, 'webkitRelativePath', { value: relativePath })
  return file
}

function setup() {
  const drive = new MockDriveApi()
  const wrapper = ({ children }: { children: ReactNode }) => <ApiProvider apis={{ drive, admin: new MockAdminApi() }}>{children}</ApiProvider>
  const { result } = renderHook(() => useUploads(vi.fn()), { wrapper })
  return { drive, result }
}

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
})
