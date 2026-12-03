import type { paths } from './schema.gen'
import type { Account, ApiToken, NewToken } from './types'

/** Anfrage eines OAuth-Clients (claude.ai-Connector), unverändert aus der Adresse von /oauth/authorize. */
// shortcut: client_name fehlt noch im Vertrag (api:-Nachtrag zu #70 beantragt), danach aus schema.gen übernehmen.
export type ConsentRequest = Omit<paths['/oauth/consent']['post']['requestBody']['content']['application/json'], 'approve'> & {
  /** Genau der angezeigte Name; der Server lehnt ab, wenn er nicht zur client_id passt. */
  client_name?: string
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
  consent(request: ConsentRequest, approve: boolean): Promise<string>
  /** GET /tokens, nur die eigenen */
  tokens(): Promise<ApiToken[]>
  /** POST /tokens; `secret` kommt nur hier und nur einmal */
  createToken(token: NewToken): Promise<{ token: ApiToken; secret: string }>
  /** DELETE /tokens/{id} */
  revokeToken(id: string): Promise<void>
}
