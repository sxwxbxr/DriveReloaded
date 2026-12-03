import { useState, type FormEvent } from 'react'
import type { DriveEntry, TokenScope } from '../../api/types'
import { isApiError } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import { errorMessage } from '../../shared/lib/errorMessage'
import { Button } from '../../shared/ui/Button'
import { Dialog, DialogActions } from '../../shared/ui/Dialog'
import formStyles from '../../shared/ui/NameDialog.module.css'

interface ShareDialogProps {
  entry: DriveEntry
  onShared: (user: string) => void
  onClose: () => void
}

/** Teilt einen eigenen Eintrag mit einem anderen Nutzer, per Nutzername. */
export function ShareDialog({ entry, onShared, onClose }: ShareDialogProps) {
  const api = useApi()
  const [user, setUser] = useState('')
  const [permission, setPermission] = useState<TokenScope>('read')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    const name = user.trim()
    if (!name) return
    setBusy(true)
    setError(null)
    try {
      await api.share(entry, name, permission)
      onShared(name)
    } catch (e) {
      setError(shareError(e))
      setBusy(false)
    }
  }

  return (
    <Dialog title={`„${entry.name}“ teilen`} onClose={onClose}>
      <form className={formStyles.form} onSubmit={submit}>
        <input aria-label="Nutzername" placeholder="Nutzername" className={formStyles.input} value={user} onChange={(e) => setUser(e.target.value)} autoComplete="off" />
        <select aria-label="Rechte" className={formStyles.input} value={permission} onChange={(e) => setPermission(e.target.value as TokenScope)}>
          <option value="read">Lesen</option>
          <option value="write">Lesen und schreiben</option>
        </select>
        {error && (
          <p role="alert" className={formStyles.error}>
            {error}
          </p>
        )}
        <DialogActions>
          <Button onClick={onClose}>Abbrechen</Button>
          <Button type="submit" variant="primary" disabled={busy || !user.trim()}>
            Teilen
          </Button>
        </DialogActions>
      </form>
    </Dialog>
  )
}

function shareError(error: unknown): string {
  // Beim Teilen meint `not_found` fast immer einen unbekannten Nutzernamen.
  if (isApiError(error, 'not_found')) return 'Nutzer oder Eintrag nicht gefunden'
  if (isApiError(error, 'vault_locked')) return 'Tresor-Einträge lassen sich nicht teilen'
  return errorMessage(error, 'Teilen fehlgeschlagen')
}
