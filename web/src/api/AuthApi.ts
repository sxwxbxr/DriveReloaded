import type { Account, ApiToken, NewToken, TokenScope } from './types'

/** Anfrage eines OAuth-Clients (claude.ai-Connector), unverändert aus der Adresse von /oauth/authorize. */
export interface ConsentRequest {
  client_id: string
  redirect_uri: string
  code_challenge: string
  scope: TokenScope
  state: string
  resource: string
}

export interface InviteInfo {
  /** Vorschlag für den Nutzernamen */
  name: string | null
  expiresAt: number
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
  /** POST /invites/{token}/register/start + finish, legt Konto und Sitzung an */
  acceptInvite(token: string, name: string): Promise<Account>
  /** POST /oauth/consent; liefert die Adresse, zu der der Browser zurück zum Client geht */
  consent(request: ConsentRequest, allow: boolean): Promise<string>
  /** GET /tokens, nur die eigenen */
  tokens(): Promise<ApiToken[]>
  /** POST /tokens; `secret` kommt nur hier und nur einmal */
  createToken(token: NewToken): Promise<{ token: ApiToken; secret: string }>
  /** DELETE /tokens/{id} */
  revokeToken(id: string): Promise<void>
}
