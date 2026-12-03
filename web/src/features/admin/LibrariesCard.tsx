import { useState } from 'react'
import type { AdminLibrary } from '../../api/adminTypes'
import { useAdminApi } from '../../app/AdminApiContext'
import { errorMessage } from '../../shared/lib/errorMessage'
import { useLoad } from '../../shared/lib/useLoad'
import { Button } from '../../shared/ui/Button'
import { Card } from '../../shared/ui/Card'
import { NameDialog } from '../../shared/ui/NameDialog'
import styles from './AdminPage.module.css'
import { MembersDialog } from './MembersDialog'

const PERMISSION_LABELS = { read: 'Lesen', write: 'Schreiben' } as const

type Step = { kind: 'idle' } | { kind: 'create'; error?: string } | { kind: 'members'; id: string }

/** Gemeinsame Bibliotheken (`@Name`) anlegen und festlegen, wer sie sieht. */
export function LibrariesCard() {
  const api = useAdminApi()
  const [loaded, reload] = useLoad(() => api.libraries(), 'libraries')
  const [step, setStep] = useState<Step>({ kind: 'idle' })

  const create = async (name: string) => {
    try {
      await api.createLibrary(name)
      setStep({ kind: 'idle' })
      reload()
    } catch (error) {
      setStep({ kind: 'create', error: errorMessage(error, 'Bibliothek konnte nicht angelegt werden') })
    }
  }

  const open = step.kind === 'members' && loaded.status === 'ready' ? loaded.data.find((l) => l.id === step.id) : undefined

  return (
    <Card title="Bibliotheken" wide busy={loaded.status === 'loading'} aside={<Button onClick={() => setStep({ kind: 'create' })}>Neue Bibliothek</Button>}>
      {loaded.status === 'error' && <p role="alert">Bibliotheken nicht verfügbar</p>}
      {loaded.status === 'ready' && loaded.data.length === 0 && <p className={styles.muted}>Keine Bibliotheken</p>}
      {loaded.status === 'ready' && loaded.data.length > 0 && (
        <div className={styles.scroller}>
          <table className={styles.table}>
            <thead>
              <tr>
                <th scope="col">Name</th>
                <th scope="col">Mitglieder</th>
                <th scope="col">
                  <span className="visually-hidden">Aktion</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {loaded.data.map((library) => (
                <tr key={library.id}>
                  <th scope="row">{library.name}</th>
                  <td className={styles.muted}>{memberSummary(library)}</td>
                  <td className={styles.num}>
                    <Button aria-label={`Mitglieder von ${library.name}`} onClick={() => setStep({ kind: 'members', id: library.id })}>
                      Mitglieder
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {step.kind === 'create' && (
        <NameDialog title="Neue Bibliothek" initialName="" submitLabel="Anlegen" error={step.error} onSubmit={create} onClose={() => setStep({ kind: 'idle' })} />
      )}
      {open && <MembersDialog library={open} onChanged={reload} onClose={() => setStep({ kind: 'idle' })} />}
    </Card>
  )
}

function memberSummary(library: AdminLibrary): string {
  if (library.members.length === 0) return '–'
  return library.members.map((m) => `${m.user} (${PERMISSION_LABELS[m.permission]})`).join(', ')
}
