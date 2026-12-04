import { useState, type FormEvent } from 'react'
import type { Vault } from '../../api/VaultApi'
import { useVaultApi } from '../../app/VaultApiContext'
import { Button } from '../../shared/ui/Button'
import { Card } from '../../shared/ui/Card'
import formStyles from '../../shared/ui/NameDialog.module.css'
import { loadVaultCrypto } from '../../vault/crypto'
import { setUnlockedVault } from '../../vault/session'
import type { RecoveryWrapping, VaultKey } from '../../vault/wasm/vault.js'
import styles from './VaultPage.module.css'
import { vaultErrorMessage } from './vaultErrors'

/** Kurze Passphrasen schützen schlecht, Argon2 hin oder her. */
const MIN_PASSPHRASE = 10

interface Draft {
  key: VaultKey
  passphrase: Uint8Array
  recovery: RecoveryWrapping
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
  const [noted, setNoted] = useState(false)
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
      setDraft({ key, passphrase: crypto.wrapPassphrase(key, passphrase), recovery: crypto.wrapRecovery(key) })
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
      setUnlockedVault(vault.id, draft.key)
      onCreated(vault)
    } catch (e) {
      setError(vaultErrorMessage(e, 'Tresor nicht angelegt'))
      setBusy(false)
    }
  }

  if (draft) {
    return (
      <Card title="Wiederherstellungsschlüssel" wide>
        <div className={styles.form}>
          <p>Ohne Passphrase öffnen nur diese 24 Wörter den Tresor. Niemand sonst kann ihn wiederherstellen.</p>
          <ol className={styles.words} aria-label="Wiederherstellungsschlüssel">
            {draft.recovery.words.split(' ').map((word, i) => (
              <li key={i}>{word}</li>
            ))}
          </ol>
          <label className={styles.row}>
            <input type="checkbox" checked={noted} onChange={(e) => setNoted(e.target.checked)} />
            Ich habe die Wörter sicher aufgeschrieben
          </label>
          {error && <p role="alert" className={formStyles.error}>{error}</p>}
          <Button variant="primary" onClick={create} disabled={!noted || busy}>
            Tresor anlegen
          </Button>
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
