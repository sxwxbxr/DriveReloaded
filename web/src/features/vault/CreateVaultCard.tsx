import { useEffect, useRef, useState, type FormEvent } from 'react'
import type { Vault } from '../../api/VaultApi'
import { useVaultApi } from '../../app/VaultApiContext'
import { Button } from '../../shared/ui/Button'
import { Card } from '../../shared/ui/Card'
import formStyles from '../../shared/ui/NameDialog.module.css'
import { loadVaultCrypto } from '../../vault/crypto'
import { pickWords } from '../../vault/pickWords'
import { setUnlockedVault } from '../../vault/session'
import type { RecoveryWrapping, VaultKey } from '../../vault/wasm/vault.js'
import styles from './VaultPage.module.css'
import { vaultErrorMessage } from './vaultErrors'

/** Kurze Passphrasen schützen schlecht, Argon2 hin oder her. */
const MIN_PASSPHRASE = 10
/** So viele Wörter fragt die Bestätigung ab; nie notierte Wörter sind bei E2EE der häufigste Datenverlust. */
const CHECKED_WORDS = 3

interface Draft {
  key: VaultKey
  passphrase: Uint8Array
  recovery: RecoveryWrapping
  /** Nummern (ab 0) der Wörter, die der Nutzer zur Bestätigung eintippt. */
  check: number[]
}

/**
 * Neuer Tresor in zwei Schritten: Passphrase wählen, dann die 24 Wörter notieren. Erst danach geht
 * etwas an den Server, damit niemand einen Tresor ohne notierten Wiederherstellungsschlüssel hat.
 */
export function CreateVaultCard({ onCreated }: { onCreated: (vault: Vault) => void }) {
  const api = useVaultApi()
  const [passphrase, setPassphrase] = useState('')
  const [repeat, setRepeat] = useState('')
  const [draft, setDraft] = useState<Draft>()
  const [checking, setChecking] = useState(false)
  const [answers, setAnswers] = useState<string[]>(Array(CHECKED_WORDS).fill(''))
  const adopted = useRef(false)

  // Ein Entwurf, der nie angelegt wird (Seite verlassen), gibt seinen Schlüssel frei.
  useEffect(() => () => {
    if (draft && !adopted.current) draft.key.free()
  }, [draft])
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string>()

  const tooShort = [...passphrase].length < MIN_PASSPHRASE
  const mismatch = repeat !== '' && repeat !== passphrase

  const prepare = async (event: FormEvent) => {
    event.preventDefault()
    if (tooShort || repeat !== passphrase) return
    setBusy(true)
    setError(undefined)
    try {
      const crypto = await loadVaultCrypto()
      const key = crypto.VaultKey.generate()
      setDraft({ key, passphrase: crypto.wrapPassphrase(key, passphrase), recovery: crypto.wrapRecovery(key), check: pickWords(24, CHECKED_WORDS) })
    } catch (e) {
      setError(vaultErrorMessage(e, 'Tresor nicht angelegt'))
    } finally {
      setBusy(false)
    }
  }

  const create = async () => {
    if (!draft) return
    setBusy(true)
    setError(undefined)
    try {
      const vault = await api.createVault('Tresor', [
        { kind: 'passphrase', data: draft.passphrase },
        { kind: 'recovery', data: draft.recovery.data },
      ])
      adopted.current = true
      setUnlockedVault(vault.id, draft.key)
      onCreated(vault)
    } catch (e) {
      setError(vaultErrorMessage(e, 'Tresor nicht angelegt'))
      setBusy(false)
    }
  }

  if (draft) {
    const words = draft.recovery.words.split(' ')
    const confirmed = draft.check.every((n, i) => answers[i]?.trim().toLowerCase() === words[n])
    return (
      <Card title="Wiederherstellungsschlüssel" wide>
        <div className={styles.form}>
          <p>Ohne Passphrase öffnen nur diese 24 Wörter den Tresor. Niemand sonst kann ihn wiederherstellen.</p>
          {!checking ? (
            <ol className={styles.words} aria-label="Wiederherstellungsschlüssel">
              {words.map((word, i) => (
                <li key={i}>{word}</li>
              ))}
            </ol>
          ) : (
            <>
              <p>Zur Kontrolle aus deinen Notizen:</p>
              <div className={styles.row}>
                {draft.check.map((n, i) => (
                  <input
                    key={n}
                    aria-label={`Wort ${n + 1}`}
                    placeholder={`Wort ${n + 1}`}
                    autoComplete="off"
                    spellCheck={false}
                    className={formStyles.input}
                    value={answers[i]}
                    onChange={(e) => setAnswers(answers.map((a, j) => (j === i ? e.target.value : a)))}
                  />
                ))}
              </div>
            </>
          )}
          {error && <p role="alert" className={formStyles.error}>{error}</p>}
          {checking ? (
            <div className={styles.row}>
              <Button onClick={() => setChecking(false)}>Zurück</Button>
              <Button variant="primary" onClick={create} disabled={!confirmed || busy}>
                Tresor anlegen
              </Button>
            </div>
          ) : (
            <Button variant="primary" onClick={() => setChecking(true)}>
              Aufgeschrieben, weiter
            </Button>
          )}
        </div>
      </Card>
    )
  }

  return (
    <Card title="Tresor anlegen" wide>
      <form className={styles.form} onSubmit={prepare}>
        <p>Inhalt und Namen werden auf diesem Gerät verschlüsselt. Der Server sieht nichts davon.</p>
        <input
          type="password"
          aria-label="Passphrase"
          placeholder={`Passphrase, mindestens ${MIN_PASSPHRASE} Zeichen`}
          autoComplete="new-password"
          className={formStyles.input}
          value={passphrase}
          onChange={(e) => setPassphrase(e.target.value)}
        />
        <input
          type="password"
          aria-label="Passphrase wiederholen"
          placeholder="Passphrase wiederholen"
          autoComplete="new-password"
          className={formStyles.input}
          aria-invalid={mismatch || undefined}
          value={repeat}
          onChange={(e) => setRepeat(e.target.value)}
        />
        {mismatch && <p className={formStyles.error}>Stimmt nicht überein</p>}
        {error && <p role="alert" className={formStyles.error}>{error}</p>}
        <Button type="submit" variant="primary" disabled={busy || tooShort || repeat !== passphrase}>
          Weiter
        </Button>
      </form>
    </Card>
  )
}

