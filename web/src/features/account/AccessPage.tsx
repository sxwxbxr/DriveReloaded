import { useState, type FormEvent } from 'react'
import type { ApiToken, NewToken, TokenKind, TokenScope } from '../../api/types'
import { useAuthApi } from '../../app/AuthApiContext'
import { formatModified, formatTime } from '../../shared/lib/format'
import { useLoad } from '../../shared/lib/useLoad'
import { Button } from '../../shared/ui/Button'
import { Card } from '../../shared/ui/Card'
import { Dialog, DialogActions } from '../../shared/ui/Dialog'
import formStyles from '../../shared/ui/NameDialog.module.css'
import styles from './AccessPage.module.css'
import { ConnectorGuide, SetupSteps, TokenHelp } from './TokenGuide'

const KINDS: Record<TokenKind, string> = { mcp: 'KI (MCP)', device: 'Gerät (Sync)' }
const SCOPES: Record<TokenScope, string> = { read: 'Nur lesen', write: 'Lesen und schreiben' }

type Step = { kind: 'idle' } | { kind: 'form'; error?: string } | { kind: 'secret'; token: NewToken; secret: string } | { kind: 'revoke'; token: ApiToken }

/** API-Tokens für Sync-Client und KI-Clients: anlegen, Geheimnis einmal zeigen, widerrufen. */
export function AccessPage() {
  const api = useAuthApi()
  const [loaded, reload] = useLoad(() => api.tokens(), 'tokens')
  const [step, setStep] = useState<Step>({ kind: 'idle' })
  const [revokeFailed, setRevokeFailed] = useState(false)

  const create = async (token: NewToken) => {
    try {
      const { secret } = await api.createToken(token)
      setStep({ kind: 'secret', token, secret })
      reload()
    } catch {
      setStep({ kind: 'form', error: 'Zugang konnte nicht angelegt werden' })
    }
  }

  const revoke = async (id: string) => {
    setStep({ kind: 'idle' })
    setRevokeFailed(false)
    await api.revokeToken(id).catch(() => setRevokeFailed(true))
    reload()
  }

  const close = () => setStep({ kind: 'idle' })

  return (
    <Card title="Zugänge für KI und Geräte" wide busy={loaded.status === 'loading'} aside={<Button onClick={() => setStep({ kind: 'form' })}>Neuer Zugang</Button>}>
      {loaded.status === 'error' && <p role="alert">Zugänge nicht verfügbar</p>}
      {loaded.status === 'ready' && loaded.data.length === 0 && <p className={styles.muted}>Keine Zugänge</p>}
      {revokeFailed && <p role="alert">Zugang konnte nicht widerrufen werden</p>}
      {loaded.status === 'ready' && loaded.data.length > 0 && (
        <div className={styles.scroller}>
          <table className={styles.table}>
            <thead>
              <tr>
                <th scope="col">Name</th>
                <th scope="col">Art</th>
                <th scope="col">Rechte</th>
                <th scope="col">Zuletzt benutzt</th>
                <th scope="col">Läuft ab</th>
                <th scope="col">
                  <span className="visually-hidden">Aktion</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {loaded.data.map((token) => (
                <tr key={token.id}>
                  <th scope="row">{token.name}</th>
                  <td>{KINDS[token.kind]}</td>
                  <td>{SCOPES[token.scope]}</td>
                  <td className={styles.muted}>{token.lastUsedAt === null ? 'Nie' : formatModified(token.lastUsedAt)}</td>
                  <td className={styles.muted}>{token.expiresAt === null ? 'Nie' : `${formatModified(token.expiresAt)} ${formatTime(token.expiresAt)}`}</td>
                  <td className={styles.end}>
                    <Button aria-label={`Zugang ${token.name} widerrufen`} onClick={() => setStep({ kind: 'revoke', token })}>
                      Widerrufen
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {step.kind === 'form' && <TokenDialog error={step.error} onSubmit={create} onClose={close} />}
      {step.kind === 'secret' && <SecretDialog token={step.token} secret={step.secret} onClose={close} />}
      {step.kind === 'revoke' && (
        <Dialog title={`Zugang „${step.token.name}“ widerrufen?`} onClose={close}>
          <DialogActions>
            <Button onClick={close}>Abbrechen</Button>
            <Button variant="primary" onClick={() => revoke(step.token.id)}>
              Widerrufen
            </Button>
          </DialogActions>
        </Dialog>
      )}
      <ConnectorGuide origin={window.location.origin} />
    </Card>
  )
}

function TokenDialog({ error, onSubmit, onClose }: { error?: string; onSubmit: (token: NewToken) => void; onClose: () => void }) {
  const [name, setName] = useState('')
  const [kind, setKind] = useState<TokenKind>('device')
  const [scope, setScope] = useState<TokenScope>('write')

  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (name.trim()) onSubmit({ name: name.trim(), kind, scope })
  }

  return (
    <Dialog title="Neuer Zugang" onClose={onClose}>
      <form className={formStyles.form} onSubmit={submit}>
        <input aria-label="Name" placeholder="Name, z. B. Laptop" className={formStyles.input} value={name} onChange={(e) => setName(e.target.value)} />
        <select aria-label="Art" className={formStyles.input} value={kind} onChange={(e) => setKind(e.target.value as TokenKind)}>
          {Object.entries(KINDS).map(([value, label]) => (
            <option key={value} value={value}>
              {label}
            </option>
          ))}
        </select>
        <select aria-label="Rechte" className={formStyles.input} value={scope} onChange={(e) => setScope(e.target.value as TokenScope)}>
          {Object.entries(SCOPES).map(([value, label]) => (
            <option key={value} value={value}>
              {label}
            </option>
          ))}
        </select>
        <TokenHelp />
        {error && (
          <p role="alert" className={formStyles.error}>
            {error}
          </p>
        )}
        <DialogActions>
          <Button onClick={onClose}>Abbrechen</Button>
          <Button type="submit" variant="primary" disabled={!name.trim()}>
            Anlegen
          </Button>
        </DialogActions>
      </form>
    </Dialog>
  )
}

/** Das Geheimnis steht nirgends sonst; nach „Fertig“ ist es weg. */
function SecretDialog({ token, secret, onClose }: { token: NewToken; secret: string; onClose: () => void }) {
  const [copied, setCopied] = useState(false)
  const copy = () =>
    navigator.clipboard?.writeText(secret).then(
      () => setCopied(true),
      () => setCopied(false),
    )

  return (
    <Dialog title={`Token für „${token.name}“`} onClose={onClose}>
      <input aria-label="Token" readOnly className={formStyles.input} value={secret} onFocus={(e) => e.currentTarget.select()} />
      <p className={styles.muted}>Wird nur jetzt angezeigt. Kopiere es, bevor du das Fenster schliesst.</p>
      <SetupSteps kind={token.kind} secret={secret} origin={window.location.origin} />
      <DialogActions>
        <Button onClick={() => void copy()}>{copied ? 'Kopiert' : 'Kopieren'}</Button>
        <Button variant="primary" onClick={onClose}>
          Fertig
        </Button>
      </DialogActions>
    </Dialog>
  )
}
