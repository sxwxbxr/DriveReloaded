import { useState } from 'react'
import { useLocation, useNavigate, useSearchParams } from 'react-router'
import type { DriveEntry } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import { folderFromPathname, folderHref, type SectionId } from '../../app/routes'
import { startDownload } from '../../shared/lib/download'
import { errorMessage } from '../../shared/lib/errorMessage'
import { joinPath, parentOf } from '../../shared/lib/paths'
import { readSetting, writeSetting } from '../../shared/lib/storage'
import { Menu, type MenuItem } from '../../shared/ui/Menu'
import type { Point } from '../../shared/ui/menuPosition'
import { NameDialog } from '../../shared/ui/NameDialog'
import { Toast } from '../../shared/ui/Toast'
import styles from './DrivePage.module.css'
import { useDriveOutlet } from './driveOutlet'
import { EmptyState } from './EmptyState'
import { isTouchScreen } from './entryEvents'
import { entryMenu, type EntryCommands } from './entryMenu'
import { FileGrid } from './FileGrid'
import { FileList } from './FileList'
import { PhotoTimeline } from './PhotoTimeline'
import { SEARCH_PARAM } from './Header'
import { LAYOUTS, type Layout } from './layout'
import { LayoutToggle } from './LayoutToggle'
import { MoveDialog } from './MoveDialog'
import { VersionsDialog } from './VersionsDialog'
import { PageHeading } from './PageHeading'
import { PreviewOverlay } from './PreviewOverlay'
import { SEARCH_SECTION, sectionById } from './sections'
import { ShareDialog } from './ShareDialog'
import { ToLibraryDialog } from './ToLibraryDialog'
import { EMPTY_SELECTION, nextSelection, type SelectMode, type Selection } from './selection'
import { SelectionBar } from './SelectionBar'
import { useEntries } from './useEntries'

const LAYOUT_KEY = 'drivereloaded.layout'

type Notice = { message: string; undo?: () => void }

export function DrivePage({ sectionId }: { sectionId: SectionId }) {
  const api = useApi()
  const navigate = useNavigate()
  const { pathname } = useLocation()
  const [params] = useSearchParams()
  const { revision, refresh, account } = useDriveOutlet()

  const query = (params.get(SEARCH_PARAM) ?? '').trim()
  const section = query ? SEARCH_SECTION : sectionById(sectionId)
  const folder = section.id === 'drive' ? folderFromPathname(pathname) : ''
  const loaded = useEntries(section, query || folder, revision)

  const [layout, setLayout] = useState<Layout>(() => readSetting(LAYOUT_KEY, LAYOUTS, 'list'))
  const [selection, setSelection] = useState<Selection>(EMPTY_SELECTION)
  const [menu, setMenu] = useState<{ entry: DriveEntry; at: Point } | null>(null)
  const [renaming, setRenaming] = useState<{ entry: DriveEntry; error?: string } | null>(null)
  const [sharing, setSharing] = useState<DriveEntry | null>(null)
  const [converting, setConverting] = useState<DriveEntry | null>(null)
  const [moving, setMoving] = useState<DriveEntry[] | null>(null)
  const [versionsOf, setVersionsOf] = useState<DriveEntry | null>(null)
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
    download: (entry) => startDownload(api.contentUrl(entry), entry.isDir ? `${entry.name}.zip` : entry.name),
    rename: (entry) => setRenaming({ entry }),
    move: (entry) => setMoving(targetsOf(entry)),
    share: (entry) => setSharing(entry),
    trash: (entry) => trashAll([entry]),
    restore: (entry) => restoreAll([entry]),
    versions: (entry) => setVersionsOf(entry),
    favorite: (entry, on) => run(() => api.setFavorite(entry, on), { message: on ? 'Zu Favoriten hinzugefügt' : 'Aus Favoriten entfernt' }),
    toLibrary: account?.isAdmin ? setConverting : undefined,
  }

  /** Speichern mit `if_match`: hat jemand die Datei inzwischen geändert, kommt 412 statt Überschreiben. */
  const saveText = async (entry: DriveEntry, text: string) => {
    const file = new File([text], entry.name, { type: entry.mime ?? 'text/plain' })
    const saved = await api.upload(parentOf(entry.path), file, undefined, entry.rev)
    setPreview({ entry: saved, src: api.contentUrl(saved) })
    refresh()
  }

  /** Nacheinander, damit ein Fehler die übrigen nicht aufhält; „Rückgängig“ holt alle zurück. */
  const trashAll = (targets: DriveEntry[]) =>
    run(async () => {
      const trashed = await settle(targets, (entry) => api.moveToTrash(entry))
      const back = trashed.done.flatMap((t) => (t ? [t.id] : []))
      const message = trashed.errors.length
        ? failure(trashed.errors, targets.length, 'nicht verschoben')
        : back.length
          ? 'In den Papierkorb verschoben'
          : 'Gelöscht'
      setNotice({ message, undo: back.length ? () => undoAll(back, (id) => api.restore(id)) : undefined })
      setSelection(EMPTY_SELECTION)
    })

  /** „Rückgängig“ schiebt jeden verschobenen Eintrag an seinen alten Ort zurück. */
  const moveAll = (selected: DriveEntry[], folder: string) =>
    run(async () => {
      setMoving(null)
      // Aus „Zuletzt“ oder der Suche kann ein Teil schon dort liegen; der bleibt einfach, wo er ist.
      const targets = selected.filter((entry) => parentOf(entry.path) !== folder)
      const moved = await settle(targets, async (entry) => ({ from: parentOf(entry.path), entry: await api.move(entry, joinPath(folder, entry.name)) }))
      const undo = () => undoAll(moved.done, ({ from, entry }) => api.move(entry, joinPath(from, entry.name)))
      setNotice({ message: moved.errors.length ? failure(moved.errors, targets.length, 'nicht verschoben') : 'Verschoben', undo: moved.done.length ? undo : undefined })
      setSelection(EMPTY_SELECTION)
    })

  /** „Rückgängig“ für mehrere Einträge; meldet, was nicht zurückkam. */
  const undoAll = <T,>(items: T[], action: (item: T) => Promise<unknown>) =>
    run(async () => {
      const undone = await settle(items, action)
      if (undone.errors.length) setNotice({ message: failure(undone.errors, items.length, 'nicht zurückgeholt') })
    })

  const restoreAll = (targets: DriveEntry[]) =>
    run(async () => {
      const restored = await settle(targets, (entry) => api.restore(entry.id))
      setNotice({ message: restored.errors.length ? failure(restored.errors, targets.length, 'nicht wiederhergestellt') : 'Wiederhergestellt' })
      setSelection(EMPTY_SELECTION)
    })

  const rename = async (entry: DriveEntry, name: string) => {
    try {
      await api.move(entry, joinPath(parentOf(entry.path), name))
      setRenaming(null)
      refresh()
    } catch (error) {
      setRenaming({ entry, error: errorMessage(error, 'Aktion fehlgeschlagen') })
    }
  }

  /** Was mit mehreren Einträgen zugleich geht; Umbenennen und Teilen bleiben beim einzelnen. */
  const selectionMenu = (targets: DriveEntry[]): MenuItem[] => {
    const { edit, restore } = section.capabilities
    if (restore) return [{ label: `${targets.length} wiederherstellen`, icon: 'recent', onSelect: () => restoreAll(targets) }]
    const items: MenuItem[] = []
    items.push({ label: 'Herunterladen', icon: 'download', onSelect: () => targets.forEach(commands.download) })
    if (edit) {
      items.push({ label: 'Verschieben', icon: 'folder', onSelect: () => setMoving(targets) })
      items.push({ label: `${targets.length} in den Papierkorb`, icon: 'trash', onSelect: () => trashAll(targets) })
    }
    return items
  }

  const changeLayout = (next: Layout) => {
    setLayout(next)
    writeSetting(LAYOUT_KEY, next)
  }

  const entries = loaded.status === 'ready' ? loaded.entries : []
  // Alte ids aus einem anderen Ordner fallen hier von selbst heraus.
  const chosen = entries.filter((e) => selection.ids.has(e.id))
  /** Wirkt auf die ganze Auswahl, wenn der Eintrag dazugehört, sonst nur auf ihn. */
  const targetsOf = (entry: DriveEntry) => (selection.ids.has(entry.id) && chosen.length > 1 ? chosen : [entry])
  // Auf Touch-Geräten zeigt die Leiste schon einen Eintrag an, sonst fände man aus der Auswahl nicht heraus.
  const showSelectionBar = chosen.length > 1 || (chosen.length === 1 && isTouchScreen())
  const menuTargets = menu ? targetsOf(menu.entry) : []
  const menuItems = !menu ? [] : menuTargets.length > 1 ? selectionMenu(menuTargets) : entryMenu(section, menu.entry, commands)
  const hasActions = section.capabilities.edit || section.capabilities.restore
  const handlers = {
    onSelect: (entry: DriveEntry, mode: SelectMode) => setSelection((current) => nextSelection(entries, current, entry.id, mode)),
    onSelectAll: () => setSelection({ ids: new Set(entries.map((e) => e.id)), anchor: null }),
    onSelectNone: () => setSelection(EMPTY_SELECTION),
    onOpen: commands.open,
    onMenu: (entry: DriveEntry, at: Point) => {
      // Auf Touch-Geräten hiesse eine Auswahl „Tippen wählt aus“; das Menü soll das nicht auslösen.
      if (!selection.ids.has(entry.id) && !isTouchScreen()) setSelection({ ids: new Set([entry.id]), anchor: entry.id })
      if (entryMenu(section, entry, commands).length > 0) setMenu({ entry, at })
    },
    onDelete: (entry: DriveEntry) => section.capabilities.edit && trashAll(targetsOf(entry)),
    selecting: chosen.length > 0,
  }

  return (
    <>
      <div className={styles.toolbar}>
        <PageHeading title={section.title} folder={folder} />
        {section.id !== 'photos' && <LayoutToggle value={layout} onChange={changeLayout} />}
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
      {showSelectionBar && <SelectionBar count={chosen.length} items={selectionMenu(chosen)} onClear={() => setSelection(EMPTY_SELECTION)} />}
      {entries.length > 0 &&
        (section.id === 'photos' ? (
          <PhotoTimeline photos={entries} selectedIds={selection.ids} hasActions={hasActions} {...handlers} />
        ) : layout === 'list' ? (
          <FileList entries={entries} selectedIds={selection.ids} hasActions={hasActions} {...handlers} />
        ) : (
          <FileGrid entries={entries} selectedIds={selection.ids} hasActions={hasActions} {...handlers} />
        ))}

      {menu && menuItems.length > 0 && (
        <Menu anchor={menu.at} label={menuTargets.length > 1 ? `Aktionen für ${menuTargets.length} Einträge` : `Aktionen für ${menu.entry.name}`} items={menuItems} onClose={() => setMenu(null)} />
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
      {versionsOf && (
        <VersionsDialog
          entry={versionsOf}
          onClose={() => setVersionsOf(null)}
          onRestore={(version) => {
            setVersionsOf(null)
            void run(() => api.restoreVersion(version.id), { message: 'Version wiederhergestellt' })
          }}
        />
      )}
      {moving && <MoveDialog targets={moving} onMove={(folder) => moveAll(moving, folder)} onClose={() => setMoving(null)} />}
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
      {converting && <ToLibraryDialog folder={converting} onConverted={refresh} onClose={() => setConverting(null)} />}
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

/** Führt `action` für jeden Eintrag nacheinander aus und sammelt, was scheiterte. */
async function settle<T, R>(items: T[], action: (item: T) => Promise<R>): Promise<{ done: R[]; errors: unknown[] }> {
  const done: R[] = []
  const errors: unknown[] = []
  for (const item of items) {
    try {
      done.push(await action(item))
    } catch (error) {
      errors.push(error)
    }
  }
  return { done, errors }
}

/** Ein Eintrag: der Grund. Mehrere: wie viele, mit dem ersten Grund. */
function failure(errors: unknown[], total: number, what: string): string {
  const reason = errorMessage(errors[0], 'Aktion fehlgeschlagen')
  return total === 1 ? reason : `${errors.length} von ${total} ${what}: ${reason}`
}
