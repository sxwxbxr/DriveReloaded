import type { AuthApi, ConsentRequest } from '../AuthApi'
import { ApiError, type ApiToken, type NewToken, type Passkey } from '../types'
import type { MockDriveApi } from './MockDriveApi'

/** Gültige Einladung im Mock: /einladung/demo. */
export const MOCK_INVITE_TOKEN = 'demo'
/** Passkey-Einladung für das bestehende Konto „Seya“. */
export const MOCK_PASSKEY_INVITE_TOKEN = 'umzug'

/** Ohne Passkey-Abfrage: der Mock meldet sofort an und ab, indem er die Sitzung der Mock-Ablage umschaltet. */
export class MockAuthApi implements AuthApi {
  private readonly drive: MockDriveApi
  private tokenList: ApiToken[] = [
    { id: 't1', name: 'Laptop', kind: 'device', scope: 'write', createdAt: 1_764_000_000, lastUsedAt: 1_764_700_000, expiresAt: null },
  ]
  private nextTokenId = 2
  private passkeyList: Passkey[] = [{ id: 'p1', name: 'Home-PC', createdAt: 1_764_000_000 }]
  private nextPasskeyId = 2

  constructor(drive: MockDriveApi) {
    this.drive = drive
  }

  async login() {
    this.drive.signedIn = true
    return this.drive.me()
  }

  async logout() {
    this.drive.signedIn = false
  }

  async consent(request: ConsentRequest, approve: boolean) {
    if (!this.drive.signedIn) throw new ApiError('unauthorized', 'Nicht angemeldet')
    const url = new URL(request.redirect_uri)
    url.searchParams.set(approve ? 'code' : 'error', approve ? `mock-${request.scope}` : 'access_denied')
    if (request.state) url.searchParams.set('state', request.state)
    return url.toString()
  }

  async invite(token: string) {
    if (token === 'abgelaufen') throw new ApiError('gone', 'Einladung abgelaufen')
    const expiresAt = Math.floor(Date.now() / 1000) + 86_400
    if (token === MOCK_PASSKEY_INVITE_TOKEN) return { name: 'Seya', expiresAt, existingAccount: true }
    if (token !== MOCK_INVITE_TOKEN) throw new ApiError('not_found', 'Einladung unbekannt')
    return { name: 'Mia', expiresAt, existingAccount: false }
  }

  async acceptInvite(token: string, name: string | null) {
    const invite = await this.invite(token)
    if (invite.existingAccount) {
      this.drive.signedIn = true
      return this.drive.me()
    }
    if (name === null) throw new ApiError('invalid_input', 'Name fehlt')
    // Wie der Vertrag: 1 bis 32 Zeichen aus Buchstaben, Ziffern, `.`, `_`, `-`, nicht mit `.` am Anfang.
    if (!/^(?!\.)[\p{L}\p{N}._-]{1,32}$/u.test(name.trim())) throw new ApiError('invalid_input', 'Name ungültig')
    this.drive.signedIn = true
    return { ...(await this.drive.me()), name: name.trim(), isAdmin: false }
  }

  async tokens() {
    return [...this.tokenList]
  }

  async createToken(input: NewToken) {
    if (input.name.trim() === '') throw new ApiError('invalid_input', 'Name fehlt')
    const token: ApiToken = { ...input, id: `t${this.nextTokenId++}`, createdAt: Math.floor(Date.now() / 1000), lastUsedAt: null, expiresAt: null }
    this.tokenList.push(token)
    return { token, secret: `dr_mock_${token.id}` }
  }

  async revokeToken(id: string) {
    if (!this.tokenList.some((t) => t.id === id)) throw new ApiError('not_found', 'Token unbekannt')
    this.tokenList = this.tokenList.filter((t) => t.id !== id)
  }

  async passkeys() {
    return [...this.passkeyList]
  }

  async addPasskey(name: string) {
    const passkey = { id: `p${this.nextPasskeyId++}`, name: name.trim() || 'Passkey', createdAt: Math.floor(Date.now() / 1000) }
    this.passkeyList.push(passkey)
    return passkey
  }

  async renamePasskey(id: string, name: string) {
    const passkey = this.passkeyList.find((p) => p.id === id)
    if (!passkey) throw new ApiError('not_found', 'Passkey unbekannt')
    passkey.name = name.trim()
    return { ...passkey }
  }

  async removePasskey(id: string) {
    if (!this.passkeyList.some((p) => p.id === id)) throw new ApiError('not_found', 'Passkey unbekannt')
    if (this.passkeyList.length === 1) throw new ApiError('conflict', 'Letzter Passkey')
    this.passkeyList = this.passkeyList.filter((p) => p.id !== id)
  }
}
