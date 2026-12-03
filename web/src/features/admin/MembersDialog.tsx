import { useState, type FormEvent } from 'react'
import type { AdminLibrary, LibraryPermission } from '../../api/adminTypes'
import { useAdminApi } from '../../app/AdminApiContext'
import { errorMessage } from '../../shared/lib/errorMessage'
import { useLoad } from '../../shared/lib/useLoad'
import { Button } from '../../shared/ui/Button'
import { Dialog, DialogActions } from '../../shared/ui/Dialog'
import formStyles from '../../shared/ui/NameDialog.module.css'
import styles from './AdminPage.module.css'

interface MembersDialogProps {
  library: AdminLibrary
  onChanged: () => void
  onClose: () => void
}

/** Mitglieder einer Bibliothek: Recht ändern, entfernen, aufnehmen. Jede Änderung gilt sofort. */
export function MembersDialog({ library, onChanged, onClose }: MembersDialogProps) {
  const api = useAdminApi()
  const [users] = useLoad(() => api.users(), 'users')
  const [newUser, setNewUser] = useState('')
  const [newPermission, setNewPermission] = useState<LibraryPermission>('read')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const change = async (request: () => Promise<void>) => {
    setBusy(true)
    setError(null)
    try {
      await request()
    } catch (e) {
      setError(errorMessage(e, 'Änderung fehlgeschlagen'))
    }
    setBusy(false)
    onChanged()
  }

  const add = (event: FormEvent) => {
    event.preventDefault()
    if (!newUser) return
    void change(() => api.setMember(library.id, newUser, newPermission)).then(() => setNewUser(''))
  }

  const candidates = users.status === 'ready' ? users.data.filter((u) => !library.members.some((m) => m.user === u.name)) : []

  return (
    <Dialog title={`Mitglieder von ${library.name}`} onClose={onClose}>
      {library.members.length === 0 && <p className={styles.muted}>Keine Mitglieder</p>}
      {library.members.length > 0 && (
        <table className={styles.table}>
          <tbody>
            {library.members.map((member) => (
              <tr key={member.user}>
                <th scope="row">{member.user}</th>
                <td>
                  <PermissionSelect
                    label={`Recht von ${member.user}`}
                    value={member.permission}
                    disabled={busy}
                    onChange={(permission) => change(() => api.setMember(library.id, member.user, permission))}
                  />
                </td>
                <td className={styles.num}>
                  <Button aria-label={`${member.user} entfernen`} disabled={busy} onClick={() => change(() => api.removeMember(library.id, member.user))}>
                    Entfernen
                  </Button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <form className={formStyles.form} onSubmit={add}>
        {users.status === 'error' && <p role="alert">Nutzer nicht verfügbar</p>}
        {candidates.length > 0 && (
          <>
            <select aria-label="Nutzer" className={formStyles.input} value={newUser} onChange={(e) => setNewUser(e.target.value)}>
              <option value="">Nutzer wählen</option>
              {candidates.map((u) => (
                <option key={u.id} value={u.name}>
                  {u.name}
                </option>
              ))}
            </select>
            <PermissionSelect label="Recht" value={newPermission} disabled={busy} onChange={setNewPermission} />
          </>
        )}
        {error && (
          <p role="alert" className={formStyles.error}>
            {error}
          </p>
        )}
        <DialogActions>
          <Button onClick={onClose}>Fertig</Button>
          {candidates.length > 0 && (
            <Button type="submit" variant="primary" disabled={busy || !newUser}>
              Aufnehmen
            </Button>
          )}
        </DialogActions>
      </form>
    </Dialog>
  )
}

interface PermissionSelectProps {
  label: string
  value: LibraryPermission
  disabled: boolean
  onChange: (permission: LibraryPermission) => void
}

function PermissionSelect({ label, value, disabled, onChange }: PermissionSelectProps) {
  return (
    <select aria-label={label} className={formStyles.input} value={value} disabled={disabled} onChange={(e) => onChange(e.target.value as LibraryPermission)}>
      <option value="read">Lesen</option>
      <option value="write">Lesen und schreiben</option>
    </select>
  )
}
