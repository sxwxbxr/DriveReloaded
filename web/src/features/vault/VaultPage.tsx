import { useEffect, useState, type FormEvent } from 'react'
import type { Vault, VaultWrapping } from '../../api/VaultApi'
import { useVaultApi } from '../../app/VaultApiContext'
import { Button } from '../../shared/ui/Button'
import { Card } from '../../shared/ui/Card'
import formStyles from '../../shared/ui/NameDialog.module.css'
import { loadVaultCrypto, type VaultCrypto } from '../../vault/crypto'
import { passkeyPrf } from '../../vault/passkeyPrf'
import { lockVault, setUnlockedVault, useUnlockedVault } from '../../vault/session'
import { CreateVaultCard } from './CreateVaultCard'
import { VaultBrowser } from './VaultBrowser'
import styles from './VaultPage.module.css'
import { vaultErrorMessage } from './vaultErrors'

/** Ende-zu-Ende verschlüsselter Tresor: anlegen, entsperren, sperren. */
export function VaultPage() {
  const api = useVaultApi()
  const unlocked = useUnlockedVault()
  const [vault, setVault] = useState<Vault | null | undefined>()
  const [error, setError] = useState<string>()

  useEffect(() => {
    // shortcut: zeigt nur den ersten Tresor, der Vertrag erlaubt mehrere; Auswahl, sobald jemand einen zweiten will
    api.listVaults().then(
      (list) => setVault(list[0] ?? null),
      (e: unknown) => setError(vaultErrorMessage(e, 'Tresor nicht geladen')),
    )
  }, [api])

  if (error) return <Card title="Tresor" wide><p role="alert">{error}</p></Card>
  if (vault === undefined) return <Card title="Tresor" wide busy><p>Lädt …</p></Card>
  if (vault === null) return <CreateVaultCard onCreated={setVault} />
  if (unlocked?.vaultId !== vault.id) return <UnlockCard vault={vault} />
  return (
    <Card title="Tresor" wide aside={<Button onClick={lockVault}>Sperren</Button>}>
      <UnlockedVaultView vault={vault} />
    </Card>
  )
}

function UnlockedVaultView({ vault }: { vault: Vault }) {
  const unlocked = useUnlockedVault()
  const [crypto, setCrypto] = useState<VaultCrypto>()
  useEffect(() => {
    // Schon geladen, sonst wäre der Tresor nicht entsperrt.
    void loadVaultCrypto().then(setCrypto)
  }, [])
  if (!unlocked || !crypto) return null
  return (
    <>
      <VaultBrowser unlocked={unlocked} crypto={crypto} />
      <AddPasskey vault={vault} />
    </>
  )
}

function UnlockCard({ vault }: { vault: Vault }) {
  const api = useVaultApi()
  const [wrappings, setWrappings] = useState<VaultWrapping[]>()
  const [passphrase, setPassphrase] = useState('')
  const [recovery, setRecovery] = useState<string>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string>()

  useEffect(() => {
    api.listWrappings(vault.id).then(setWrappings, (e: unknown) => setError(vaultErrorMessage(e, 'Tresor nicht geladen')))
  }, [api, vault.id])

  const passkeys = wrappings?.filter((w) => w.kind === 'passkey') ?? []
  const hasPassphrase = wrappings?.some((w) => w.kind === 'passphrase') ?? false

  const attempt = async (open: (crypto: Awaited<ReturnType<typeof loadVaultCrypto>>, list: VaultWrapping[]) => Promise<void> | void) => {
    if (!wrappings) return
    setBusy(true)
    setError(undefined)
    try {
      await open(await loadVaultCrypto(), wrappings)
    } catch (e) {
      setError(vaultErrorMessage(e, 'Entsperren fehlgeschlagen'))
    } finally {
      setBusy(false)
    }
  }

  const withPasskey = () =>
    attempt(async (crypto, list) => {
      const targets = list
        .filter((w) => w.kind === 'passkey')
        .map((w) => ({ wrapping: w, info: crypto.describeWrapping(w.data) }))
      const { credentialId, output } = await passkeyPrf(targets.map((t) => ({ credentialId: t.info.credentialId!, prfSalt: t.info.prfSalt! })))
      const match = targets.find((t) => equalBytes(t.info.credentialId!, credentialId))
      if (!match) throw new Error('Unbekannter Passkey')
      setUnlockedVault(vault.id, crypto.unlockWithPrf(match.wrapping.data, output))
    })

  const withSecret = (event: FormEvent) => {
    event.preventDefault()
    void attempt((crypto, list) => {
      const kind = recovery === undefined ? 'passphrase' : 'recovery'
      const secret = recovery ?? passphrase
      // Mehrere Hüllen derselben Art (z. B. alte und neue Passphrase): die erste, die passt.
      let lastError: unknown = new Error('Keine Hülle')
      for (const w of list.filter((w) => w.kind === kind)) {
        try {
          setUnlockedVault(vault.id, kind === 'passphrase' ? crypto.unlockWithPassphrase(w.data, secret) : crypto.unlockWithRecovery(w.data, secret))
          return
        } catch (e) {
          lastError = e
        }
      }
      throw lastError
    })
  }

  return (
    <Card title="Tresor gesperrt" wide busy={!wrappings}>
      <form className={styles.form} onSubmit={withSecret}>
        {passkeys.length > 0 && recovery === undefined && (
          <Button variant="primary" onClick={withPasskey} disabled={busy}>
            Mit Passkey entsperren
          </Button>
        )}
        {recovery === undefined ? (
          hasPassphrase && (
            <div className={styles.row}>
              <input
                type="password"
                aria-label="Passphrase"
                placeholder="Passphrase"
                autoComplete="current-password"
                className={formStyles.input}
                value={passphrase}
                onChange={(e) => setPassphrase(e.target.value)}
              />
              <Button type="submit" disabled={busy || passphrase === ''}>
                Entsperren
              </Button>
            </div>
          )
        ) : (
          <>
            <textarea
              aria-label="Wiederherstellungsschlüssel"
              placeholder="24 Wörter"
              className={styles.recovery}
              value={recovery}
              onChange={(e) => setRecovery(e.target.value)}
            />
            <Button type="submit" variant="primary" disabled={busy || recovery.trim() === ''}>
              Entsperren
            </Button>
          </>
        )}
        {error && <p role="alert" className={formStyles.error}>{error}</p>}
        <button type="button" className={styles.link} onClick={() => setRecovery(recovery === undefined ? '' : undefined)}>
          {recovery === undefined ? 'Wiederherstellungsschlüssel verwenden' : 'Zurück'}
        </button>
      </form>
    </Card>
  )
}

/** Passkey dieses Geräts als weiteren Entsperrweg; braucht einen Passkey mit PRF. */
function AddPasskey({ vault }: { vault: Vault }) {
  const api = useVaultApi()
  const unlocked = useUnlockedVault()
  const [state, setState] = useState<'idle' | 'busy' | 'done'>('idle')
  const [error, setError] = useState<string>()

  const add = async () => {
    if (!unlocked) return
    setState('busy')
    setError(undefined)
    try {
      const crypto = await loadVaultCrypto()
      const salt = crypto.newPrfSalt()
      const { credentialId, output } = await passkeyPrf([], salt)
      const data = crypto.wrapPasskey(unlocked.key, credentialId, salt, output)
      await api.addWrapping(vault.id, { kind: 'passkey', label: null, data })
      setState('done')
    } catch (e) {
      setError(vaultErrorMessage(e, 'Passkey nicht hinzugefügt'))
      setState('idle')
    }
  }

  return (
    <div className={styles.form}>
      <div className={styles.row}>
        <Button onClick={add} disabled={state !== 'idle'}>
          Passkey zum Entsperren hinzufügen
        </Button>
        {state === 'done' && <span role="status">Eingerichtet</span>}
      </div>
      {error && <p role="alert" className={formStyles.error}>{error}</p>}
    </div>
  )
}

function equalBytes(a: Uint8Array, b: Uint8Array): boolean {
  return a.length === b.length && a.every((byte, i) => byte === b[i])
}
