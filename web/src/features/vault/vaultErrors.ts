import { errorMessage } from '../../shared/lib/errorMessage'
import { vaultCryptoErrorCode } from '../../vault/crypto'
import { PrfUnsupportedError } from '../../vault/passkeyPrf'

/** Text zu Fehlern beim Anlegen und Entsperren; Krypto-Fehler kommen als Code aus vault-crypto. */
export function vaultErrorMessage(error: unknown, fallback: string): string {
  if (error instanceof PrfUnsupportedError) return 'Dieser Passkey kann den Tresor nicht entsperren'
  const code = vaultCryptoErrorCode(error)
  if (code === 'decrypt') return 'Passt nicht'
  if (code === 'invalid_input') return 'Ungültige Eingabe'
  return errorMessage(error, fallback)
}
