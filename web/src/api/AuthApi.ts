import type { Account } from './types'

export interface InviteInfo {
  /** Vorschlag für den Nutzernamen */
  name: string | null
  expiresAt: number
}

/**
 * Anmelden mit Passkey und Annehmen einer Einladung. Die WebAuthn-Abläufe stecken in der
 * Umsetzung; die Oberfläche sieht nur das Ergebnis.
 * shortcut: Endpunkte nach dem Vorschlag an den Server-Kern (noch nicht im Vertrag), anpassen sobald festgelegt.
 */
export interface AuthApi {
  /** POST /auth/login/start + finish */
  login(): Promise<Account>
  /** POST /auth/logout */
  logout(): Promise<void>
  /** GET /invites/{token} */
  invite(token: string): Promise<InviteInfo>
  /** POST /invites/{token}/register/start + finish, legt Konto und Sitzung an */
  acceptInvite(token: string, name: string): Promise<Account>
}
