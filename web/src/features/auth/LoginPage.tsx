import { errorMessage } from '../../shared/lib/errorMessage'
import { useState } from 'react'
import { useNavigate, useSearchParams } from 'react-router'
import { isApiError } from '../../api/types'
import { Logo } from '../../app/layout/Logo'
import { NEXT_PARAM, safeNext } from '../../app/routes'
import { useAuthApi } from '../../app/AuthApiContext'
import { Button } from '../../shared/ui/Button'
import styles from './AuthPage.module.css'

export function LoginPage() {
  const auth = useAuthApi()
  const navigate = useNavigate()
  const [params] = useSearchParams()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const login = async () => {
    setBusy(true)
    setError(null)
    try {
      await auth.login()
      navigate(safeNext(params.get(NEXT_PARAM)), { replace: true })
    } catch (e) {
      setError(isApiError(e, 'unauthorized') ? 'Anmeldung fehlgeschlagen' : errorMessage(e, 'Anmeldung fehlgeschlagen'))
      setBusy(false)
    }
  }

  return (
    <main className={styles.page}>
      <div className={styles.card}>
        <Logo />
        <h1 className={styles.title}>Anmelden</h1>
        {error && (
          <p role="alert" className={styles.error}>
            {error}
          </p>
        )}
        <Button variant="primary" className={styles.submit} onClick={login} disabled={busy}>
          Mit Passkey anmelden
        </Button>
      </div>
    </main>
  )
}
