import { describe, expect, it } from 'vitest'
import { MockVaultApi } from './MockVaultApi'

const bytes = (...b: number[]) => new Uint8Array(b)
const BLOB = 'abcdefghijklmnop'

describe('MockVaultApi', () => {
  it('protects the directory with if_match and keeps old versions', async () => {
    const api = new MockVaultApi()
    const vault = await api.createVault('Privat', [{ kind: 'passphrase', data: bytes(1) }])
    expect(await api.getDirectory(vault.id)).toBeNull()

    const first = await api.putDirectory(vault.id, bytes(1))
    await expect(api.putDirectory(vault.id, bytes(2))).rejects.toMatchObject({ code: 'conflict' })
    await expect(api.putDirectory(vault.id, bytes(2), 'alt')).rejects.toMatchObject({ code: 'precondition_failed' })
    const second = await api.putDirectory(vault.id, bytes(2, 2), first.directoryRev!)

    expect(await api.getDirectory(vault.id)).toEqual({ data: bytes(2, 2), rev: second.directoryRev })
    expect(await api.getDirectory(vault.id, first.directoryRev!)).toEqual({ data: bytes(1), rev: first.directoryRev })
    expect((await api.listDirectoryVersions(vault.id)).map((v) => v.id)).toEqual([second.directoryRev, first.directoryRev])
    expect(second).toMatchObject({ usedBytes: 2, trashBytes: 1 })
  })

  it('keeps blobs immutable, also while in the trash', async () => {
    const api = new MockVaultApi()
    const { id } = await api.createVault('Privat', [{ kind: 'recovery', data: bytes(1) }])
    await expect(api.putBlob(id, 'kurz', bytes(1))).rejects.toMatchObject({ code: 'invalid_input' })
    await api.putBlob(id, BLOB, bytes(7))
    await expect(api.putBlob(id, BLOB, bytes(8))).rejects.toMatchObject({ code: 'conflict' })

    await api.deleteBlob(id, BLOB)
    expect(await api.listBlobs(id)).toEqual([])
    await expect(api.putBlob(id, BLOB, bytes(8))).rejects.toMatchObject({ code: 'conflict' })
    await api.restoreBlob(id, BLOB)
    expect(await api.getBlob(id, BLOB)).toEqual(bytes(7))
  })

  it('never removes the last wrapping', async () => {
    const api = new MockVaultApi()
    const { id } = await api.createVault('Privat', [{ kind: 'recovery', data: bytes(1) }])
    const [only] = await api.listWrappings(id)
    await expect(api.deleteWrapping(id, only!.id)).rejects.toMatchObject({ code: 'conflict' })
    const second = await api.addWrapping(id, { kind: 'passphrase', data: bytes(2), label: 'Neu' })
    await api.deleteWrapping(id, only!.id)
    expect(await api.listWrappings(id)).toEqual([second])
  })
})
