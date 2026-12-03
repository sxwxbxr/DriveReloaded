import { useState } from 'react'
import { Navigate, useLocation, useSearchParams } from 'react-router'
import type { ConsentRequest } from '../../api/AuthApi'
import { isApiError } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import { useAuthApi } from '../../app/AuthApiContext'
import { Logo } from '../../app/layout/Logo'
import { loginHref } from '../../app/routes'
import { leavePage } from '../../shared/lib/leavePage'
import { useLoad } from '../../shared/lib/useLoad'
import { Button } from '../../shared/ui/Button'
import styles from './AuthPage.module.css'

/** Liest die Anfrage aus der Adresse, die /oauth/authorize gebaut hat; `null`, wenn etwas fehlt. */
function consentRequest(params: URLSearchParams): ConsentRequest | null {
  const [client_id, redirect_uri, code_challenge, state] = ['client_id', 'redirect_uri', 'code_challenge', 'state'].map((k) => params.get(k))
  if (!client_id || !redirect_uri || !code_challenge || !state) return null
  const scope = params.get('scope') === 'read' ? 'read' : 'write'
  return { client_id, redirect_uri, code_challenge, scope, state, resource: params.get('resource') ?? '' }
}

/** Zustimmung für einen OAuth-Client (claude.ai-Connector). Der Name aus der Adresse dient nur der Anzeige, der Server prüft selbst. */
export function ConsentPage() {
  const api = useApi()
  const auth = useAuthApi()
  const { pathname, search } = useLocation()
  const [params] = useSearchParams()
  const [me] = useLoad(() => api.me(), 'me')
  const request = consentRequest(params)
  const [readOnly, setReadOnly] = useState(request?.scope === 'read')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  if (me.status === 'error' && isApiError(me.error, 'unauthorized')) return <Navigate to={loginHref(pathname + search)} replace />

  const answer = async (allow: boolean) => {
    if (!request) return
    setBusy(true)
    setError(null)
    try {
      leavePage(await auth.consent({ ...request, scope: readOnly ? 'read' : 'write' }, allow))
    } catch (e) {
      setError(isApiError(e, 'invalid_input') ? 'Anfrage ungültig' : 'Server nicht erreichbar')
      setBusy(false)
    }
  }

  return (
    <main className={styles.page}>
      <div className={styles.card}>
        <Logo />
        <h1 className={styles.title}>{params.get('client_name') || 'Unbekannte Anwendung'}</h1>
        {!request ? (
          <p role="alert" className={styles.error}>
            Anfrage ungültig
          </p>
        ) : (
          <>
            <label className={styles.check}>
              <input type="checkbox" checked={readOnly} disabled={request.scope === 'read'} onChange={(e) => setReadOnly(e.target.checked)} />
              Nur lesen
            </label>
            {error && (
              <p role="alert" className={styles.error}>
                {error}
              </p>
            )}
            <div className={styles.buttons}>
              <Button onClick={() => answer(false)} disabled={busy || me.status !== 'ready'}>
                Ablehnen
              </Button>
              <Button variant="primary" onClick={() => answer(true)} disabled={busy || me.status !== 'ready'}>
                Erlauben
              </Button>
            </div>
          </>
        )}
      </div>
    </main>
  )
}
