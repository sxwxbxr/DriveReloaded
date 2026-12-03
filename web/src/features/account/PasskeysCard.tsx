import { useState } from 'react'
import type { Passkey } from '../../api/types'
import { isApiError } from '../../api/types'
import { useAuthApi } from '../../app/AuthApiContext'
import { errorMessage } from '../../shared/lib/errorMessage'
import { formatModified } from '../../shared/lib/format'
import { useLoad } from '../../shared/lib/useLoad'
import { Button } from '../../shared/ui/Button'
import { Card } from '../../shared/ui/Card'
import { Dialog, DialogActions } from '../../shared/ui/Dialog'
import { NameDialog } from '../../shared/ui/NameDialog'
import { useDriveOutlet } from '../drive/driveOutlet'
import styles from './AccessPage.module.css'

type Step =
  | { kind: 'idle' }
  | { kind: 'add'; error?: string }
  | { kind: 'rename'; passkey: Passkey; error?: string }
  | { kind: 'remove'; passkey: Passkey }

/** Eigene Passkeys: weiteren anlegen (z. B. fürs Handy), umbenennen, entfernen. */
export function PasskeysCard() {
  const api = useAuthApi()
  const { refresh } = useDriveOutlet()
  const [loaded, reload] = useLoad(() => api.passkeys(), 'passkeys')
  const [step, setStep] = useState<Step>({ kind: 'idle' })
  const [removeError, setRemoveError] = useState<string | null>(null)
  const close = () => setStep({ kind: 'idle' })

  const add = async (name: string) => {
    try {
      await api.addPasskey(name)
      close()
      reload()
    } catch (error) {
      setStep({ kind: 'add', error: errorMessage(error, 'Passkey konnte nicht angelegt werden') })
    }
  }

  const rename = async (passkey: Passkey, name: string) => {
    try {
      await api.renamePasskey(passkey.id, name)
      close()
      reload()
    } catch (error) {
      setStep({ kind: 'rename', passkey, error: errorMessage(error, 'Passkey konnte nicht umbenannt werden') })
    }
  }

  const remove = async (passkey: Passkey) => {
    close()
    setRemoveError(null)
    try {
      await api.removePasskey(passkey.id)
      // War es der Passkey dieser Sitzung, ist sie jetzt beendet; das Layout prüft /me und führt zur Anmeldung.
      refresh()
    } catch (error) {
      setRemoveError(isApiError(error, 'conflict') ? 'Der letzte Passkey bleibt, sonst kommst du nicht mehr hinein' : errorMessage(error, 'Passkey konnte nicht entfernt werden'))
    }
    reload()
  }

  return (
    <Card title="Passkeys" wide busy={loaded.status === 'loading'} aside={<Button onClick={() => setStep({ kind: 'add' })}>Passkey hinzufügen</Button>}>
      {loaded.status === 'error' && <p role="alert">Passkeys nicht verfügbar</p>}
      {removeError && <p role="alert">{removeError}</p>}
      {loaded.status === 'ready' && (
        <div className={styles.scroller}>
          <table className={styles.table}>
            <thead>
              <tr>
                <th scope="col">Name</th>
                <th scope="col">Hinzugefügt</th>
                <th scope="col">
                  <span className="visually-hidden">Aktion</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {loaded.data.map((passkey) => (
                <tr key={passkey.id}>
                  <th scope="row">{passkey.name}</th>
                  <td className={styles.muted}>{formatModified(passkey.createdAt)}</td>
                  <td className={styles.end}>
                    <Button aria-label={`Passkey ${passkey.name} umbenennen`} onClick={() => setStep({ kind: 'rename', passkey })}>
                      Umbenennen
                    </Button>{' '}
                    <Button aria-label={`Passkey ${passkey.name} entfernen`} onClick={() => setStep({ kind: 'remove', passkey })}>
                      Entfernen
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {step.kind === 'add' && <NameDialog title="Passkey hinzufügen" initialName="" submitLabel="Weiter" error={step.error} onSubmit={add} onClose={close} />}
      {step.kind === 'rename' && (
        <NameDialog
          title="Passkey umbenennen"
          initialName={step.passkey.name}
          submitLabel="Umbenennen"
          error={step.error}
          onSubmit={(name) => rename(step.passkey, name)}
          onClose={close}
        />
      )}
      {step.kind === 'remove' && (
        <Dialog title={`Passkey „${step.passkey.name}“ entfernen?`} onClose={close}>
          <p className={styles.muted}>Geräte, die mit diesem Passkey angemeldet sind, werden abgemeldet.</p>
          <DialogActions>
            <Button onClick={close}>Abbrechen</Button>
            <Button variant="primary" onClick={() => remove(step.passkey)}>
              Entfernen
            </Button>
          </DialogActions>
        </Dialog>
      )}
    </Card>
  )
}
