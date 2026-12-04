import { useEffect, useMemo, useRef, useState, type ChangeEvent, type DragEvent } from 'react'
import type { DriveEntry, EntryId } from '../../api/types'
import { useVaultApi } from '../../app/VaultApiContext'
import { joinPath, segmentsOf } from '../../shared/lib/paths'
import { Button } from '../../shared/ui/Button'
import { Menu } from '../../shared/ui/Menu'
import type { Point } from '../../shared/ui/menuPosition'
import { NameDialog } from '../../shared/ui/NameDialog'
import formStyles from '../../shared/ui/NameDialog.module.css'
import { EmptyState } from '../drive/EmptyState'
import { FileList } from '../drive/FileList'
import type { VaultCrypto } from '../../vault/crypto'
import type { UnlockedVault } from '../../vault/session'
import { childrenOf, VaultFiles, VaultFileTooLargeError, VaultMismatchError, type VaultDirectory } from '../../vault/vaultFiles'
import styles from './VaultPage.module.css'
import { vaultErrorMessage } from './vaultErrors'
import { VaultVersionsDialog } from './VaultVersionsDialog'

/** Dateien im entsperrten Tresor: Ordner, Hochladen (auch per Ablegen), Herunterladen, Löschen. */
export function VaultBrowser({ unlocked, crypto }: { unlocked: UnlockedVault; crypto: VaultCrypto }) {
  const api = useVaultApi()
  const files = useMemo(() => new VaultFiles(api, crypto, unlocked.vaultId, unlocked.key), [api, crypto, unlocked])
  const [directory, setDirectory] = useState<VaultDirectory>()
  const [folder, setFolder] = useState('')
  const [selected, setSelected] = useState<ReadonlySet<EntryId>>(new Set())
  const [menu, setMenu] = useState<{ entry: DriveEntry; at: Point } | null>(null)
  const [naming, setNaming] = useState(false)
  const [versions, setVersions] = useState(false)
  const [busy, setBusy] = useState<string>()
  const [error, setError] = useState<string>()
  const input = useRef<HTMLInputElement>(null)

  useEffect(() => {
    files.load().then(
      ({ directory }) => setDirectory(directory),
      (e: unknown) => setError(vaultErrorMessage(e, 'Tresor nicht geladen')),
    )
  }, [files])

  const run = async (label: string, work: () => Promise<VaultDirectory | void>) => {
    setBusy(label)
    setError(undefined)
    try {
      const next = await work()
      if (next) setDirectory(next)
    } catch (e) {
      setError(e instanceof VaultMismatchError || e instanceof VaultFileTooLargeError ? e.message : vaultErrorMessage(e, `${label} fehlgeschlagen`))
    } finally {
      setBusy(undefined)
    }
  }

  const upload = (chosen: File[]) =>
    run('Hochladen', async () => {
      let next: VaultDirectory | undefined
      // Nacheinander: jede Datei braucht den neusten Verzeichnisstand.
      for (const file of chosen) next = await files.upload(folder, file)
      return next
    })

  const open = (entry: DriveEntry) => {
    if (entry.isDir) {
      setFolder(entry.path)
      setSelected(new Set())
      return
    }
    void run('Öffnen', async () => {
      const file = directory?.files.find((f) => f.path === entry.path)
      if (file) saveBytes(entry.name, await files.download(file))
    })
  }

  const remove = (entry: DriveEntry) => run('Löschen', () => files.remove([entry.path]))

  const onFilesChosen = (event: ChangeEvent<HTMLInputElement>) => {
    const chosen = [...(event.target.files ?? [])]
    event.target.value = ''
    if (chosen.length > 0) void upload(chosen)
  }

  const onDrop = (event: DragEvent) => {
    event.preventDefault()
    const dropped = [...event.dataTransfer.files]
    if (dropped.length > 0) void upload(dropped)
  }

  const entries = directory ? childrenOf(directory, folder) : []
  const crumbs = segmentsOf(folder)

  return (
    <div
      className={styles.browser}
      onDragOver={(event) => {
        if (event.dataTransfer.types.includes('Files')) event.preventDefault()
      }}
      onDrop={onDrop}
    >
      <div className={styles.row}>
        <nav aria-label="Ordner im Tresor" className={styles.row}>
          <button type="button" className={styles.link} onClick={() => setFolder('')}>
            Tresor
          </button>
          {crumbs.map((name, i) => (
            <span key={i} className={styles.row}>
              /
              <button type="button" className={styles.link} onClick={() => setFolder(crumbs.slice(0, i + 1).join('/'))}>
                {name}
              </button>
            </span>
          ))}
        </nav>
        <span className={styles.spacer} />
        <Button onClick={() => setVersions(true)} disabled={!directory || !!busy}>
          Frühere Stände
        </Button>
        <Button onClick={() => setNaming(true)} disabled={!directory || !!busy}>
          Neuer Ordner
        </Button>
        <Button variant="primary" onClick={() => input.current?.click()} disabled={!directory || !!busy}>
          Hochladen
        </Button>
        <input ref={input} type="file" multiple hidden onChange={onFilesChosen} data-testid="vault-upload" />
      </div>
      {busy && <p role="status">{busy} …</p>}
      {error && <p role="alert" className={formStyles.error}>{error}</p>}
      {directory && entries.length === 0 && <EmptyState icon="vault" label="Leer" />}
      {entries.length > 0 && (
        <FileList
          entries={entries}
          selectedIds={selected}
          hasActions
          selecting={false}
          onSelect={(entry) => setSelected(new Set([entry.id]))}
          onSelectAll={() => setSelected(new Set(entries.map((e) => e.id)))}
          onSelectNone={() => setSelected(new Set())}
          onOpen={open}
          onMenu={(entry, at) => setMenu({ entry, at })}
          onDelete={(entry) => void remove(entry)}
        />
      )}
      {menu && (
        <Menu
          anchor={menu.at}
          label={menu.entry.name}
          onClose={() => setMenu(null)}
          items={[
            { label: menu.entry.isDir ? 'Öffnen' : 'Herunterladen', icon: menu.entry.isDir ? 'folder' : 'download', onSelect: () => open(menu.entry) },
            'separator',
            { label: 'Löschen', icon: 'trash', danger: true, onSelect: () => void remove(menu.entry) },
          ]}
        />
      )}
      {versions && (
        <VaultVersionsDialog
          vaultId={unlocked.vaultId}
          onClose={() => setVersions(false)}
          onRestore={(rev) => {
            setVersions(false)
            setFolder('')
            void run('Wiederherstellen', async () => {
              const { directory, missing } = await files.restoreVersion(rev)
              if (missing.length > 0) setError(`Nicht mehr vorhanden und weggelassen: ${missing.join(', ')}`)
              return directory
            })
          }}
        />
      )}
      {naming && (
        <NameDialog
          title="Neuer Ordner"
          initialName="Neuer Ordner"
          submitLabel="Erstellen"
          onSubmit={(name) => {
            setNaming(false)
            void run('Ordner anlegen', () => files.createFolder(joinPath(folder, name.normalize('NFC'))))
          }}
          onClose={() => setNaming(false)}
        />
      )}
    </div>
  )
}

/** Entschlüsselte Datei an den Browser geben; die URL lebt nur für diesen Klick. */
function saveBytes(name: string, bytes: Uint8Array) {
  const url = URL.createObjectURL(new Blob([bytes as BlobPart]))
  const link = Object.assign(document.createElement('a'), { href: url, download: name })
  link.click()
  setTimeout(() => URL.revokeObjectURL(url), 0)
}
