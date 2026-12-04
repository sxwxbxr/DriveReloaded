// @vitest-environment node
import { readFileSync } from 'node:fs'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import { MockVaultApi } from '../api/mock/MockVaultApi'
import * as wasm from './wasm/vault.js'
import { childrenOf, MAX_VAULT_FILE_BYTES, newBlobId, VaultFiles, VaultFileTooLargeError, VaultMismatchError } from './vaultFiles'

beforeAll(() => {
  wasm.initSync({ module: readFileSync(new URL('./wasm/vault_bg.wasm', import.meta.url)) })
})

async function setup() {
  const api = new MockVaultApi()
  const key = wasm.VaultKey.generate()
  const vault = await api.createVault('Tresor', [wasm.wrapRecovery(key)].map((r) => ({ kind: 'recovery' as const, data: r.data })))
  return { api, vault, files: new VaultFiles(api, wasm, vault.id, key), key }
}

const text = (name: string, content: string) => new File([content], name, { lastModified: 1_733_300_000_000 })

describe('VaultFiles', () => {
  it('uploads, lists and downloads files; the server only sees ciphertext', async () => {
    const { api, vault, files } = await setup()
    await files.createFolder('Steuern')
    const directory = await files.upload('Steuern', text('2025.txt', 'geheim'))

    expect(childrenOf(directory, '').map((e) => [e.name, e.isDir])).toEqual([['Steuern', true]])
    expect(childrenOf(directory, 'Steuern').map((e) => [e.name, e.size, e.modified])).toEqual([['2025.txt', 6, 1_733_300_000]])
    const [file] = directory.files
    expect(new TextDecoder().decode(await files.download(file!))).toBe('geheim')

    const stored = await api.getBlob(vault.id, file!.blob)
    expect(new TextDecoder().decode(stored)).not.toContain('geheim')
    expect(new TextDecoder().decode((await api.getDirectory(vault.id))!.data)).not.toContain('Steuern')
  })

  it('moves replaced and deleted blobs to the vault trash', async () => {
    const { api, vault, files } = await setup()
    const first = (await files.upload('', text('a.txt', 'eins'))).files[0]!
    const second = (await files.upload('', text('a.txt', 'zwei'))).files[0]!
    expect(second.blob).not.toBe(first.blob)
    expect((await api.listTrash(vault.id)).map((b) => b.id)).toEqual([first.blob])

    await files.createFolder('Ordner/Unter')
    const inside = (await files.upload('Ordner/Unter', text('b.txt', 'drei'))).files.find((f) => f.path === 'Ordner/Unter/b.txt')!
    const after = await files.remove(['Ordner'])
    expect(after.folders).toEqual([])
    expect(after.files.map((f) => f.path)).toEqual(['a.txt'])
    expect((await api.listTrash(vault.id)).map((b) => b.id)).toContain(inside.blob)
  })

  it('rejects a blob the server swapped for another entry', async () => {
    const { files } = await setup()
    await files.upload('', text('a.txt', 'eins'))
    const directory = await files.upload('', text('b.txt', 'zwei'))
    const [a, b] = directory.files
    await expect(files.download({ ...a!, blob: b!.blob })).rejects.toBeInstanceOf(VaultMismatchError)
  })

  it('retries on a concurrent directory change instead of overwriting it', async () => {
    const { api, vault, files, key } = await setup()
    await files.createFolder('Alt')
    const stale = await api.getDirectory(vault.id)
    await new VaultFiles(api, wasm, vault.id, key).createFolder('Vom Sync-Client')
    vi.spyOn(api, 'getDirectory').mockResolvedValueOnce(stale)

    const directory = await files.createFolder('Vom Browser')
    expect(directory.folders).toEqual(['Alt', 'Vom Sync-Client', 'Vom Browser'])
  })

  it('restores an earlier state together with its trashed blobs', async () => {
    const { api, vault, files } = await setup()
    await files.upload('', text('a.txt', 'eins'))
    const [before] = await api.listDirectoryVersions(vault.id)
    await files.remove(['a.txt'])

    const { directory: restored, missing } = await files.restoreVersion(before!.id)
    expect(missing).toEqual([])
    expect(restored.files.map((f) => f.path)).toEqual(['a.txt'])
    expect(new TextDecoder().decode(await files.download(restored.files[0]!))).toBe('eins')
    expect(await api.listTrash(vault.id)).toEqual([])
    expect((await files.load()).directory.files.map((f) => f.path)).toEqual(['a.txt'])
  })

  it('leaves out files whose blob is gone for good when restoring', async () => {
    const { api, vault, files } = await setup()
    await files.upload('', text('a.txt', 'eins'))
    await files.upload('', text('b.txt', 'zwei'))
    const [before] = await api.listDirectoryVersions(vault.id)
    await files.remove(['a.txt'])
    // Papierkorb nach 30 Tagen geleert.
    vi.spyOn(api, 'listTrash').mockResolvedValueOnce([])

    const { directory, missing } = await files.restoreVersion(before!.id)
    expect(missing).toEqual(['a.txt'])
    expect(directory.files.map((f) => f.path)).toEqual(['b.txt'])
  })

  it('refuses files too large for one request before reading them', async () => {
    const { api, vault, files } = await setup()
    const huge = new File([], 'Film.mkv')
    Object.defineProperty(huge, 'size', { value: MAX_VAULT_FILE_BYTES + 1 })
    const read = vi.spyOn(huge, 'arrayBuffer')
    await expect(files.upload('', huge)).rejects.toBeInstanceOf(VaultFileTooLargeError)
    expect(read).not.toHaveBeenCalled()
    expect(await api.listBlobs(vault.id)).toEqual([])
  })

  it('rejects content that does not match the blake3 of the entry', async () => {
    const { files } = await setup()
    const [file] = (await files.upload('', text('a.txt', 'eins'))).files
    await expect(files.download({ ...file!, blake3: '00'.repeat(32) })).rejects.toBeInstanceOf(VaultMismatchError)
  })

  it('makes blob ids that fit the contract', () => {
    expect(newBlobId()).toMatch(/^[A-Za-z0-9_-]{16,64}$/)
    expect(newBlobId()).not.toBe(newBlobId())
  })
})
