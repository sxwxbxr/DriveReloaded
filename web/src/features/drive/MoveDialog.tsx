import { useEffect, useRef, useState } from 'react'
import type { DriveEntry } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import { errorMessage } from '../../shared/lib/errorMessage'
import { joinPath, parentOf, segmentsOf } from '../../shared/lib/paths'
import { useLoad } from '../../shared/lib/useLoad'
import { Button } from '../../shared/ui/Button'
import { Dialog, DialogActions } from '../../shared/ui/Dialog'
import { Icon } from '../../shared/ui/Icon'
import styles from './MoveDialog.module.css'

interface MoveDialogProps {
  targets: DriveEntry[]
  onMove: (folder: string) => void
  onClose: () => void
}

/** Ordner wählen, in den `targets` verschoben werden; startet im Ordner des ersten Eintrags. */
export function MoveDialog({ targets, onMove, onClose }: MoveDialogProps) {
  const api = useApi()
  const [folder, setFolder] = useState(() => parentOf(targets[0]!.path))
  const [listing] = useLoad(() => api.listFolder(folder), folder)
  const folders = listing.status === 'ready' ? listing.data.filter((e) => e.isDir) : []
  const blocked = blockReason(targets, folder)
  // Nach einem Ordnerwechsel ist der geklickte Knopf weg; der Fokus geht auf die neue Liste.
  const list = useRef<HTMLUListElement>(null)
  const first = useRef(true)
  useEffect(() => {
    if (first.current) first.current = false
    else list.current?.focus()
  }, [folder])
  const title = targets.length === 1 ? `„${targets[0]!.name}“ verschieben` : `${targets.length} Einträge verschieben`

  return (
    <Dialog title={title} onClose={onClose}>
      <div className={styles.where}>
        {folder && (
          <Button className={styles.up} onClick={() => setFolder(parentOf(folder))}>
            ← {folderName(parentOf(folder))}
          </Button>
        )}
        <span className={styles.current}>{folderName(folder)}</span>
      </div>
      <ul ref={list} tabIndex={-1} className={styles.list} aria-label={`Ordner in ${folderName(folder)}`} aria-busy={listing.status === 'loading'}>
        {listing.status === 'error' && <li className={styles.note}>{errorMessage(listing.error, 'Ordner nicht lesbar')}</li>}
        {listing.status === 'ready' && folders.length === 0 && <li className={styles.note}>Keine Unterordner</li>}
        {folders.map((entry) => (
          <li key={entry.id}>
            <button
              type="button"
              className={styles.folder}
              disabled={isInside(joinPath(folder, entry.name), targets)}
              onClick={() => setFolder(joinPath(folder, entry.name))}
            >
              <Icon name="folder" />
              {entry.name}
            </button>
          </li>
        ))}
      </ul>
      {blocked && <p className={styles.note}>{blocked}</p>}
      <DialogActions>
        <Button onClick={onClose}>Abbrechen</Button>
        <Button variant="primary" disabled={!!blocked} onClick={() => onMove(folder)}>
          Hierher verschieben
        </Button>
      </DialogActions>
    </Dialog>
  )
}

function folderName(path: string): string {
  return segmentsOf(path).at(-1) ?? 'Meine Ablage'
}

/** Ein Ordner kann nicht in sich selbst oder einen seiner Unterordner. */
function isInside(folder: string, targets: DriveEntry[]): boolean {
  return targets.some((t) => t.isDir && (folder === t.path || folder.startsWith(`${t.path}/`)))
}

function blockReason(targets: DriveEntry[], folder: string): string | undefined {
  if (isInside(folder, targets)) return 'Ein Ordner kann nicht in sich selbst verschoben werden'
  if (targets.every((t) => parentOf(t.path) === folder)) return 'Liegt schon hier'
  return undefined
}
