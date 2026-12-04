import { useState } from 'react'
import { useLocation, useNavigate, useSearchParams } from 'react-router'
import type { DriveEntry, EntryId } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import { folderFromPathname, folderHref, type SectionId } from '../../app/routes'
import { startDownload } from '../../shared/lib/download'
import { errorMessage } from '../../shared/lib/errorMessage'
import { joinPath, parentOf } from '../../shared/lib/paths'
import { readSetting, writeSetting } from '../../shared/lib/storage'
import { Menu } from '../../shared/ui/Menu'
import type { Point } from '../../shared/ui/menuPosition'
import { NameDialog } from '../../shared/ui/NameDialog'
import { Toast } from '../../shared/ui/Toast'
import styles from './DrivePage.module.css'
import { useDriveOutlet } from './driveOutlet'
import { EmptyState } from './EmptyState'
import { entryMenu, type EntryCommands } from './entryMenu'
import { FileGrid } from './FileGrid'
import { FileList } from './FileList'
import { SEARCH_PARAM } from './Header'
import { LAYOUTS, type Layout } from './layout'
import { LayoutToggle } from './LayoutToggle'
import { PageHeading } from './PageHeading'
import { PreviewOverlay } from './PreviewOverlay'
import { SEARCH_SECTION, sectionById } from './sections'
import { ShareDialog } from './ShareDialog'
import { useEntries } from './useEntries'

const LAYOUT_KEY = 'drivereloaded.layout'

type Notice = { message: string; undo?: () => void }

export function DrivePage({ sectionId }: { sectionId: SectionId }) {
  const api = useApi()
  const navigate = useNavigate()
  const { pathname } = useLocation()
  const [params] = useSearchParams()
  const { revision, refresh } = useDriveOutlet()

  const query = (params.get(SEARCH_PARAM) ?? '').trim()
  const section = query ? SEARCH_SECTION : sectionById(sectionId)
  const folder = section.id === 'drive' ? folderFromPathname(pathname) : ''
  const loaded = useEntries(section, query || folder, revision)

  const [layout, setLayout] = useState<Layout>(() => readSetting(LAYOUT_KEY, LAYOUTS, 'list'))
  const [selectedId, setSelectedId] = useState<EntryId | null>(null)
  const [menu, setMenu] = useState<{ entry: DriveEntry; at: Point } | null>(null)
  const [renaming, setRenaming] = useState<{ entry: DriveEntry; error?: string } | null>(null)
  const [sharing, setSharing] = useState<DriveEntry | null>(null)
  const [preview, setPreview] = useState<{ entry: DriveEntry; src: string } | null>(null)
  const [notice, setNotice] = useState<Notice | null>(null)

  /** Führt eine Änderung aus, meldet das Ergebnis und lädt neu. */
  const run = async (action: () => Promise<unknown>, success?: Notice) => {
    setNotice(null)
    try {
      await action()
      if (success) setNotice(success)
    } catch (error) {
      setNotice({ message: errorMessage(error, 'Aktion fehlgeschlagen') })
    }
    refresh()
  }

  const commands: EntryCommands = {
    open: (entry) => {
      if (entry.isDir && section.capabilities.browse) navigate(folderHref(entry.path))
      else if (!entry.isDir) setPreview({ entry, src: api.contentUrl(entry) })
    },
    download: (entry) => startDownload(api.contentUrl(entry), entry.name),
    rename: (entry) => setRenaming({ entry }),
    share: (entry) => setSharing(entry),
    trash: (entry) =>
      run(async () => {
        const trashed = await api.moveToTrash(entry)
        if (!trashed) return setNotice({ message: 'Gelöscht' })
        setNotice({ message: 'In den Papierkorb verschoben', undo: () => run(() => api.restore(trashed.id)) })
      }),
    restore: (entry) => run(() => api.restore(entry.id), { message: 'Wiederhergestellt' }),
  }

  /** Speichern mit `if_match`: hat jemand die Datei inzwischen geändert, kommt 412 statt Überschreiben. */
  const saveText = async (entry: DriveEntry, text: string) => {
    const file = new File([text], entry.name, { type: entry.mime ?? 'text/plain' })
    const saved = await api.upload(parentOf(entry.path), file, undefined, entry.rev)
    setPreview({ entry: saved, src: api.contentUrl(saved) })
    refresh()
  }

  const rename = async (entry: DriveEntry, name: string) => {
    try {
      await api.move(entry, joinPath(parentOf(entry.path), name))
      setRenaming(null)
      refresh()
    } catch (error) {
      setRenaming({ entry, error: errorMessage(error, 'Aktion fehlgeschlagen') })
    }
  }

  const changeLayout = (next: Layout) => {
    setLayout(next)
    writeSetting(LAYOUT_KEY, next)
  }

  const entries = loaded.status === 'ready' ? loaded.entries : []
  const menuItems = menu ? entryMenu(section, menu.entry, commands) : []
  const hasActions = section.capabilities.edit || section.capabilities.restore
  const handlers = {
    onSelect: (entry: DriveEntry) => setSelectedId(entry.id),
    onOpen: commands.open,
    onMenu: (entry: DriveEntry, at: Point) => {
      setSelectedId(entry.id)
      if (entryMenu(section, entry, commands).length > 0) setMenu({ entry, at })
    },
    onDelete: (entry: DriveEntry) => section.capabilities.edit && commands.trash(entry),
  }

  return (
    <>
      <div className={styles.toolbar}>
        <PageHeading title={section.title} folder={folder} />
        <LayoutToggle value={layout} onChange={changeLayout} />
      </div>

      {loaded.status === 'loading' && <div className={styles.status} aria-busy="true" />}
      {loaded.status === 'error' && (
        <p role="alert" className={styles.status}>
          {loaded.message}
        </p>
      )}
      {loaded.status === 'ready' && entries.length === 0 && (
        <EmptyState icon={section.id === 'drive' ? 'folder' : section.icon} label="Leer" />
      )}
      {entries.length > 0 &&
        (layout === 'list' ? (
          <FileList entries={entries} selectedId={selectedId} hasActions={hasActions} {...handlers} />
        ) : (
          <FileGrid entries={entries} selectedId={selectedId} hasActions={hasActions} {...handlers} />
        ))}

      {menu && menuItems.length > 0 && (
        <Menu anchor={menu.at} label={`Aktionen für ${menu.entry.name}`} items={menuItems} onClose={() => setMenu(null)} />
      )}
      {renaming && (
        <NameDialog
          title="Umbenennen"
          initialName={renaming.entry.name}
          submitLabel="OK"
          error={renaming.error}
          onSubmit={(name) => rename(renaming.entry, name)}
          onClose={() => setRenaming(null)}
        />
      )}
      {sharing && (
        <ShareDialog
          entry={sharing}
          onShared={(user) => {
            setSharing(null)
            setNotice({ message: `Mit ${user} geteilt` })
          }}
          onClose={() => setSharing(null)}
        />
      )}
      {preview && (
        <PreviewOverlay
          entry={preview.entry}
          src={preview.src}
          onDownload={() => commands.download(preview.entry)}
          onClose={() => setPreview(null)}
          onSave={section.capabilities.edit && !preview.entry.vault ? (text) => saveText(preview.entry, text) : undefined}
        />
      )}
      {notice && (
        <Toast
          message={notice.message}
          actionLabel={notice.undo ? 'Rückgängig' : undefined}
          onAction={notice.undo}
          onClose={() => setNotice(null)}
        />
      )}
    </>
  )
}
