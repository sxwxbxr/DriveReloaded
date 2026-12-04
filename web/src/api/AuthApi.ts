import type { paths } from './schema.gen'
import type { Account, ApiToken, NewToken, Passkey } from './types'

/** Anfrage eines OAuth-Clients (claude.ai-Connector), unverändert aus der Adresse von /oauth/authorize. */
/** `client_name` ist genau der angezeigte Name; der Server lehnt ab, wenn er nicht zur client_id passt. */
export type ConsentRequest = Omit<paths['/oauth/consent']['post']['requestBody']['content']['application/json'], 'approve'>

export interface InviteInfo {
  /** Vorschlag für den Nutzernamen; bei `existingAccount` der feste Kontoname */
  name: string | null
  expiresAt: number
  /** Link fügt einem bestehenden Konto einen Passkey hinzu (z. B. nach Umzug auf eine neue Adresse). */
  existingAccount: boolean
}

/**
 * Anmelden mit Passkey und Annehmen einer Einladung. Die WebAuthn-Abläufe stecken in der
 * Umsetzung; die Oberfläche sieht nur das Ergebnis.
 */
export interface AuthApi {
  /** POST /auth/login/start + finish */
  login(): Promise<Account>
  /** POST /auth/logout */
  logout(): Promise<void>
  /** GET /invites/{token} */
  invite(token: string): Promise<InviteInfo>
  /** POST /invites/{token}/register/start + finish, legt Konto (bei `existingAccount` nur den Passkey) und Sitzung an; `name: null` bei `existingAccount` */
  acceptInvite(token: string, name: string | null): Promise<Account>
  /** POST /oauth/consent; liefert die Adresse, zu der der Browser zurück zum Client geht */
  consent(request: ConsentRequest, approve: boolean): Promise<string>
  /** GET /tokens, nur die eigenen */
  tokens(): Promise<ApiToken[]>
  /** POST /tokens; `secret` kommt nur hier und nur einmal */
  createToken(token: NewToken): Promise<{ token: ApiToken; secret: string }>
  /** DELETE /tokens/{id} */
  revokeToken(id: string): Promise<void>
  /** GET /me/passkeys, älteste zuerst */
  passkeys(): Promise<Passkey[]>
  /** POST /me/passkeys/register/start + finish; meldet bei `reauth_required` neu an und versucht es einmal neu */
  addPasskey(name: string): Promise<Passkey>
  /** PATCH /me/passkeys/{id} */
  renamePasskey(id: string, name: string): Promise<Passkey>
  /** DELETE /me/passkeys/{id}; der letzte Passkey gibt `conflict`; Neuanmeldung wie bei `addPasskey` */
  removePasskey(id: string): Promise<void>
}
