import type { AuthApi } from '../AuthApi'
import { ApiError } from '../types'
import type { MockDriveApi } from './MockDriveApi'

/** Gültige Einladung im Mock: /einladung/demo. */
export const MOCK_INVITE_TOKEN = 'demo'

/** Ohne Passkey-Abfrage: der Mock meldet sofort an und ab, indem er die Sitzung der Mock-Ablage umschaltet. */
export class MockAuthApi implements AuthApi {
  private readonly drive: MockDriveApi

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

  async invite(token: string) {
    if (token === 'abgelaufen') throw new ApiError('gone', 'Einladung abgelaufen')
    if (token !== MOCK_INVITE_TOKEN) throw new ApiError('not_found', 'Einladung unbekannt')
    return { name: 'Mia', expiresAt: Math.floor(Date.now() / 1000) + 86_400 }
  }

  async acceptInvite(token: string, name: string) {
    await this.invite(token)
    // Wie der Vertrag: 1 bis 32 Zeichen aus Buchstaben, Ziffern, `.`, `_`, `-`, nicht mit `.` am Anfang.
    if (!/^(?!\.)[\p{L}\p{N}._-]{1,32}$/u.test(name.trim())) throw new ApiError('invalid_input', 'Name ungültig')
    this.drive.signedIn = true
    return { ...(await this.drive.me()), name: name.trim(), isAdmin: false }
  }
}
