import { errorMessage } from '../../shared/lib/errorMessage'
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
  const [client_id, redirect_uri, code_challenge] = ['client_id', 'redirect_uri', 'code_challenge'].map((k) => params.get(k))
  if (!client_id || !redirect_uri || !code_challenge || params.get('code_challenge_method') !== 'S256' || !URL.canParse(redirect_uri)) return null
  const state = params.get('state')
  const resource = params.get('resource')
  const client_name = params.get('client_name')
  return {
    client_id,
    redirect_uri,
    code_challenge,
    code_challenge_method: 'S256',
    // Wie /oauth/authorize: ohne Angabe nur lesen.
    scope: params.get('scope') === 'write' ? 'write' : 'read',
    ...(state === null ? {} : { state }),
    ...(resource === null ? {} : { resource }),
    ...(client_name ? { client_name } : {}),
  }
}

/** Nur https oder http auf dem eigenen Rechner (Loopback-Clients nach RFC 8252), nie `javascript:` o. ä. */
function isSafeRedirect(url: string): boolean {
  if (!URL.canParse(url)) return false
  const { protocol, hostname } = new URL(url)
  return protocol === 'https:' || (protocol === 'http:' && ['localhost', '127.0.0.1', '[::1]'].includes(hostname))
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

  const answer = async (approve: boolean) => {
    if (!request) return
    setBusy(true)
    setError(null)
    try {
      const redirect = await auth.consent({ ...request, scope: readOnly ? 'read' : 'write' }, approve)
      if (isSafeRedirect(redirect)) return leavePage(redirect)
      setError('Anfrage ungültig')
      setBusy(false)
    } catch (e) {
      setError(isApiError(e, 'invalid_input') ? 'Anfrage ungültig' : errorMessage(e, 'Zustimmung fehlgeschlagen'))
      setBusy(false)
    }
  }

  return (
    <main className={styles.page}>
      <div className={styles.card}>
        <Logo />
        <h1 className={styles.title}>{params.get('client_name') || 'Unbekannte Anwendung'}</h1>
        {/* client_name wählt der Client selbst; massgeblich ist, wohin der Code geht. */}
        {request && <p className={styles.host}>{new URL(request.redirect_uri).host}</p>}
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
