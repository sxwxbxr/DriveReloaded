import { useState } from 'react'
import type { Invite, NewInvite } from '../../api/adminTypes'
import { useAdminApi } from '../../app/AdminApiContext'
import { formatBytes, formatModified, formatTime } from '../../shared/lib/format'
import { useLoad } from '../../shared/lib/useLoad'
import { Button } from '../../shared/ui/Button'
import { Card } from '../../shared/ui/Card'
import { Dialog, DialogActions } from '../../shared/ui/Dialog'
import formStyles from '../../shared/ui/NameDialog.module.css'
import styles from './AdminPage.module.css'
import { InviteDialog } from './InviteDialog'

type Step = { kind: 'idle' } | { kind: 'form'; error?: string } | { kind: 'link'; url: string } | { kind: 'revoke'; invite: Invite }

export function InvitesCard() {
  const api = useAdminApi()
  const [loaded, reload] = useLoad(() => api.invites(), 'invites')
  const [step, setStep] = useState<Step>({ kind: 'idle' })
  const [failed, setFailed] = useState(false)

  const create = async (invite: NewInvite) => {
    try {
      const { url } = await api.createInvite(invite)
      setStep({ kind: 'link', url })
      reload()
    } catch {
      setStep({ kind: 'form', error: 'Einladung konnte nicht angelegt werden' })
    }
  }

  const revoke = async (id: string) => {
    setStep({ kind: 'idle' })
    setFailed(false)
    await api.revokeInvite(id).catch(() => setFailed(true))
    reload()
  }

  return (
    <Card title="Einladungen" wide busy={loaded.status === 'loading'} aside={<Button onClick={() => setStep({ kind: 'form' })}>Einladen</Button>}>
      {loaded.status === 'error' && <p role="alert">Einladungen nicht verfügbar</p>}
      {loaded.status === 'ready' && loaded.data.length === 0 && <p className={styles.muted}>Keine offenen Einladungen</p>}
      {failed && <p role="alert">Einladung konnte nicht zurückgezogen werden</p>}
      {loaded.status === 'ready' && loaded.data.length > 0 && (
        <div className={styles.scroller}>
          <table className={styles.table}>
            <thead>
              <tr>
                <th scope="col">Name</th>
                <th scope="col">Rolle</th>
                <th scope="col">Kontingent</th>
                <th scope="col">Erstellt</th>
                <th scope="col">Gültig bis</th>
                <th scope="col">
                  <span className="visually-hidden">Aktion</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {loaded.data.map((invite) => (
                <tr key={invite.id}>
                  {/* Ohne Vorschlag wählt die eingeladene Person ihren Namen selbst. */}
                  <th scope="row">{invite.name ?? 'Wählt die Person selbst'}</th>
                  <td>{invite.existingAccount ? 'Passkey für Konto' : invite.isAdmin ? 'Admin' : 'Nutzer'}</td>
                  <td>{invite.quotaBytes === null ? 'Unbegrenzt' : formatBytes(invite.quotaBytes)}</td>
                  <td className={styles.muted}>
                    {formatModified(invite.createdAt)} {formatTime(invite.createdAt)}
                  </td>
                  <td className={styles.muted}>
                    {formatModified(invite.expiresAt)} {formatTime(invite.expiresAt)}
                  </td>
                  <td className={styles.num}>
                    <Button aria-label={`Einladung ${invite.name ?? invite.id} zurückziehen`} onClick={() => setStep({ kind: 'revoke', invite })}>
                      Zurückziehen
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {step.kind === 'form' && <InviteDialog error={step.error} onSubmit={create} onClose={() => setStep({ kind: 'idle' })} />}
      {step.kind === 'revoke' && (
        <Dialog title="Einladung zurückziehen?" onClose={() => setStep({ kind: 'idle' })}>
          <DialogActions>
            <Button onClick={() => setStep({ kind: 'idle' })}>Abbrechen</Button>
            <Button variant="primary" onClick={() => revoke(step.invite.id)}>
              Zurückziehen
            </Button>
          </DialogActions>
        </Dialog>
      )}
      {step.kind === 'link' && (
        <Dialog title="Einladungslink" onClose={() => setStep({ kind: 'idle' })}>
          <input aria-label="Link" readOnly className={formStyles.input} value={step.url} onFocus={(e) => e.currentTarget.select()} />
          <DialogActions>
            <Button onClick={() => void navigator.clipboard?.writeText(step.url)}>Kopieren</Button>
            <Button variant="primary" onClick={() => setStep({ kind: 'idle' })}>
              Fertig
            </Button>
          </DialogActions>
        </Dialog>
      )}
    </Card>
  )
}
