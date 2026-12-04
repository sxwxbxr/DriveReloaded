import { useCallback, useRef, useState, type ChangeEvent, type DragEvent } from 'react'
import { Navigate, Outlet, useLocation, useNavigate } from 'react-router'
import { isApiError } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import { useAuthApi } from '../../app/AuthApiContext'
import { folderFromPathname, folderHref, LOGIN_ROUTE, loginHref, sectionFromPathname } from '../../app/routes'
import { errorMessage } from '../../shared/lib/errorMessage'
import { useLoad } from '../../shared/lib/useLoad'
import { NameDialog } from '../../shared/ui/NameDialog'
import { Toast } from '../../shared/ui/Toast'
import { droppedFiles } from './droppedFiles'
import type { DriveOutletContext } from './driveOutlet'
import styles from './DriveLayout.module.css'
import { Header } from './Header'
import { Sidebar } from './Sidebar'
import { ReplaceDialog } from './ReplaceDialog'
import { UploadPanel } from './UploadPanel'
import { useUploads, type ReplaceAnswer } from './useUploads'

/** Rahmen der Nutzerseite: Kopfzeile, Navigation, „Neu“-Aktionen und Upload-Anzeige. */
export function DriveLayout() {
  const api = useApi()
  const auth = useAuthApi()
  const navigate = useNavigate()
  const { pathname, search } = useLocation()
  const [revision, setRevision] = useState(0)
  const [folderDialog, setFolderDialog] = useState<{ error?: string } | null>(null)
  const [dragging, setDragging] = useState(false)
  const [dropFailed, setDropFailed] = useState(false)
  const fileInput = useRef<HTMLInputElement>(null)
  const folderInput = useRef<HTMLInputElement>(null)

  const refresh = useCallback(() => setRevision((r) => r + 1), [])
  const [replacing, setReplacing] = useState<{ name: string; resolve: (answer: ReplaceAnswer) => void } | null>(null)
  const askReplace = useCallback((name: string) => new Promise<ReplaceAnswer>((resolve) => setReplacing({ name, resolve })), [])
  const uploads = useUploads(refresh, askReplace)
  const [accountState] = useLoad(() => api.me(), `me:${revision}`)
  const account = accountState.status === 'ready' ? accountState.data : null

  // Neues landet im geöffneten Ordner; ausserhalb der Ablage in ihrer Wurzel.
  const inDrive = sectionFromPathname(pathname) === 'drive'
  const targetFolder = inDrive ? folderFromPathname(pathname) : ''
  // Im Tresor nie unverschlüsselt in die Ablage hochladen: dort lädt die Tresor-Seite selbst hoch.
  const inVault = sectionFromPathname(pathname) === 'vault'

  const createFolder = async (name: string) => {
    try {
      await api.createFolder(targetFolder, name)
      setFolderDialog(null)
      refresh()
      if (!inDrive) navigate(folderHref(targetFolder))
    } catch (error) {
      setFolderDialog({ error: errorMessage(error, 'Ordner konnte nicht angelegt werden') })
    }
  }

  const logout = async () => {
    await auth.logout().catch(() => undefined)
    navigate(LOGIN_ROUTE, { replace: true })
  }

  if (accountState.status === 'error' && isApiError(accountState.error, 'unauthorized')) {
    return <Navigate to={loginHref(pathname + search)} replace />
  }

  const uploadFiles = (files: File[]) => {
    if (files.length === 0) return
    void uploads.start(files, targetFolder, account?.maxUploadBytes)
    if (!inDrive) navigate(folderHref(targetFolder))
  }

  const onFilesChosen = (event: ChangeEvent<HTMLInputElement>) => {
    const files = [...(event.target.files ?? [])]
    event.target.value = ''
    uploadFiles(files)
  }

  const onDragOver = (event: DragEvent) => {
    if (!event.dataTransfer.types.includes('Files')) return
    event.preventDefault()
    event.dataTransfer.dropEffect = 'copy'
    setDragging(true)
  }

  const onDragLeave = (event: DragEvent) => {
    if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDragging(false)
  }

  const onDrop = (event: DragEvent) => {
    event.preventDefault()
    setDragging(false)
    setDropFailed(false)
    droppedFiles(event.dataTransfer).then(uploadFiles, () => setDropFailed(true))
  }

  return (
    <div className={styles.app}>
      <Header account={account} onLogout={logout} />
      <div className={styles.body}>
        <Sidebar
          account={account}
          onNewFolder={() => setFolderDialog({})}
          onUploadFiles={() => fileInput.current?.click()}
          onUploadFolder={() => folderInput.current?.click()}
          showNew={!inVault}
        />
        <main
          className={dragging ? `${styles.main} ${styles.dropTarget}` : styles.main}
          onDragOver={inVault ? undefined : onDragOver}
          onDragLeave={inVault ? undefined : onDragLeave}
          onDrop={inVault ? undefined : onDrop}
        >
          <Outlet context={{ revision, refresh, account } satisfies DriveOutletContext} />
        </main>
      </div>

      <input ref={fileInput} type="file" multiple hidden onChange={onFilesChosen} data-testid="upload-files" />
      <input
        ref={folderInput}
        type="file"
        multiple
        hidden
        onChange={onFilesChosen}
        {...{ webkitdirectory: '' }}
        data-testid="upload-folder"
      />

      {folderDialog && (
        <NameDialog
          title="Neuer Ordner"
          initialName="Neuer Ordner"
          submitLabel="Erstellen"
          error={folderDialog.error}
          onSubmit={createFolder}
          onClose={() => setFolderDialog(null)}
        />
      )}
      {replacing && (
        <ReplaceDialog
          name={replacing.name}
          onChoose={(answer) => {
            setReplacing(null)
            replacing.resolve(answer)
          }}
        />
      )}
      <UploadPanel items={uploads.items} onCancel={uploads.cancel} onRetry={uploads.retry} onClose={uploads.clear} />
      {dropFailed && <Toast message="Abgelegte Dateien konnten nicht gelesen werden" onClose={() => setDropFailed(false)} />}
    </div>
  )
}
