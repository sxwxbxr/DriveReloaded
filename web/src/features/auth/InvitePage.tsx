import { errorMessage } from '../../shared/lib/errorMessage'
import { useState, type FormEvent } from 'react'
import { useNavigate, useParams } from 'react-router'
import { isApiError } from '../../api/types'
import { useAuthApi } from '../../app/AuthApiContext'
import { Logo } from '../../app/layout/Logo'
import { ROUTES } from '../../app/routes'
import { useLoad } from '../../shared/lib/useLoad'
import { Button } from '../../shared/ui/Button'
import styles from './AuthPage.module.css'

/** Einladungslink: Name wählen (bei bestehendem Konto entfällt das), Passkey anlegen, danach angemeldet in der Ablage. */
export function InvitePage() {
  const { token = '' } = useParams()
  const auth = useAuthApi()
  const navigate = useNavigate()
  const [invite] = useLoad(() => auth.invite(token), `invite:${token}`)
  const [name, setName] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const shownName = name ?? (invite.status === 'ready' ? (invite.data.name ?? '') : '')
  const existing = invite.status === 'ready' && invite.data.existingAccount

  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (!existing && !shownName.trim()) return
    setBusy(true)
    setError(null)
    try {
      await auth.acceptInvite(token, existing ? null : shownName.trim())
      navigate(ROUTES.drive, { replace: true })
    } catch (e) {
      setError(
        isApiError(e, 'conflict')
          ? 'Name bereits vergeben'
          : isApiError(e, 'invalid_input')
            ? 'Name ungültig'
            : isApiError(e, 'unauthorized')
              ? 'Passkey nicht angelegt'
              : errorMessage(e, 'Konto konnte nicht angelegt werden'),
      )
      setBusy(false)
    }
  }

  return (
    <main className={styles.page}>
      <div className={styles.card}>
        <Logo />
        <h1 className={styles.title}>{existing ? 'Passkey hinzufügen' : 'Konto anlegen'}</h1>
        {invite.status === 'error' && (
          <p role="alert" className={styles.error}>
            Einladung ungültig oder abgelaufen
          </p>
        )}
        {invite.status === 'ready' && (
          <form className={styles.form} onSubmit={submit}>
            {existing ? (
              <p>Für das Konto {invite.data.name}</p>
            ) : (
              <input
                aria-label="Name"
                placeholder="Name"
                autoComplete="username"
                className={styles.input}
                value={shownName}
                onChange={(e) => setName(e.target.value)}
              />
            )}
            {error && (
              <p role="alert" className={styles.error}>
                {error}
              </p>
            )}
            <Button type="submit" variant="primary" className={styles.submit} disabled={busy || (!existing && !shownName.trim())}>
              Passkey erstellen
            </Button>
          </form>
        )}
      </div>
    </main>
  )
}
