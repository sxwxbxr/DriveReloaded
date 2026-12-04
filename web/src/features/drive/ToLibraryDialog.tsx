import { useState } from 'react'
import type { AdminLibrary } from '../../api/adminTypes'
import type { DriveEntry } from '../../api/types'
import { useAdminApi } from '../../app/AdminApiContext'
import { errorMessage } from '../../shared/lib/errorMessage'
import { NameDialog } from '../../shared/ui/NameDialog'
import { MembersDialog } from '../admin/MembersDialog'

interface ToLibraryDialogProps {
  folder: DriveEntry
  /** Der Ordner ist aus der eigenen Ablage verschwunden. */
  onConverted: () => void
  onClose: () => void
}

/** Macht einen eigenen Ordner zur Bibliothek und fragt danach gleich, wer sie sehen darf. */
export function ToLibraryDialog({ folder, onConverted, onClose }: ToLibraryDialogProps) {
  const admin = useAdminApi()
  const [error, setError] = useState<string>()
  const [library, setLibrary] = useState<AdminLibrary | null>(null)

  const convert = async (name: string) => {
    try {
      setLibrary(await admin.createLibrary(name, folder.path))
      onConverted()
    } catch (e) {
      setError(errorMessage(e, 'Umwandeln fehlgeschlagen'))
    }
  }

  // MembersDialog zeigt die Liste aus der Prop; nach jeder Änderung den neuen Stand holen.
  const reload = async () => {
    const id = library?.id
    const fresh = (await admin.libraries().catch(() => [])).find((l) => l.id === id)
    if (fresh) setLibrary(fresh)
  }

  if (library) return <MembersDialog library={library} onChanged={() => void reload()} onClose={onClose} />
  return <NameDialog title="In Bibliothek umwandeln" initialName={libraryName(folder.name)} submitLabel="Umwandeln" error={error} onSubmit={convert} onClose={onClose} />
}

/** Bibliotheksnamen erlauben nur Buchstaben, Ziffern, `.`, `_` und `-`, höchstens 32 Zeichen. */
function libraryName(folderName: string): string {
  return folderName.replace(/[^A-Za-z0-9._-]+/g, '-').slice(0, 32)
}
