import { useState, type FormEvent } from 'react'
import type { NewInvite } from '../../api/adminTypes'
import { useAdminApi } from '../../app/AdminApiContext'
import { useLoad } from '../../shared/lib/useLoad'
import { Button } from '../../shared/ui/Button'
import { Dialog, DialogActions } from '../../shared/ui/Dialog'
import formStyles from '../../shared/ui/NameDialog.module.css'

const GB = 1024 ** 3
const VALIDITY = [
  { hours: 24, label: '1 Tag' },
  { hours: 168, label: '7 Tage' },
  { hours: 720, label: '30 Tage' },
] as const

interface InviteDialogProps {
  error?: string
  onSubmit: (invite: NewInvite) => void
  onClose: () => void
}

/** Neue Einladung: Name und Kontingent sind freiwillig. Für ein bestehendes Konto nur ein weiterer Passkey. */
export function InviteDialog({ error, onSubmit, onClose }: InviteDialogProps) {
  const api = useAdminApi()
  const [users] = useLoad(() => api.users(), 'users')
  const [user, setUser] = useState('')
  const [name, setName] = useState('')
  const [quotaGb, setQuotaGb] = useState('')
  const [validHours, setValidHours] = useState<number>(168)
  const quota = quotaGb.trim() === '' ? null : Number(quotaGb.replace(',', '.'))
  const quotaValid = quota === null || (Number.isFinite(quota) && quota > 0)

  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (!quotaValid) return
    onSubmit({ name: name.trim() || null, user: user || null, quotaBytes: quota === null ? null : Math.round(quota * GB), validHours })
  }

  return (
    <Dialog title="Nutzer einladen" onClose={onClose}>
      <form className={formStyles.form} onSubmit={submit}>
        <select aria-label="Für" className={formStyles.input} value={user} onChange={(e) => setUser(e.target.value)}>
          <option value="">Neues Konto</option>
          {users.status === 'ready' &&
            users.data.map((u) => (
              <option key={u.id} value={u.name}>
                Passkey für {u.name}
              </option>
            ))}
        </select>
        {!user && (
          <>
            <input aria-label="Name" placeholder="Name" className={formStyles.input} value={name} onChange={(e) => setName(e.target.value)} />
            <input
              aria-label="Kontingent in GB"
              placeholder="Kontingent in GB"
              inputMode="decimal"
              className={formStyles.input}
              value={quotaGb}
              aria-invalid={quotaValid ? undefined : true}
              onChange={(e) => setQuotaGb(e.target.value)}
            />
          </>
        )}
        <select aria-label="Gültig" className={formStyles.input} value={validHours} onChange={(e) => setValidHours(Number(e.target.value))}>
          {VALIDITY.map((v) => (
            <option key={v.hours} value={v.hours}>
              {v.label}
            </option>
          ))}
        </select>
        {error && (
          <p role="alert" className={formStyles.error}>
            {error}
          </p>
        )}
        <DialogActions>
          <Button onClick={onClose}>Abbrechen</Button>
          <Button type="submit" variant="primary" disabled={!quotaValid}>
            Einladen
          </Button>
        </DialogActions>
      </form>
    </Dialog>
  )
}
