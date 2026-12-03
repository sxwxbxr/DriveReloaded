import type { AuthApi, InviteInfo } from '../AuthApi'
import type { components, paths } from '../schema.gen'
import type { Account } from '../types'
import { ApiError } from '../types'
import { toAccount } from './HttpDriveApi'
import { apiUrl, requestJson } from './request'

type WireMe = components['schemas']['Me']
type WireInvite = paths['/invites/{token}']['get']['responses'][200]['content']['application/json']

/** WebAuthn nach Level 3: der Server liefert die Optionen als JSON, der Browser antwortet mit `toJSON()`. */
export class HttpAuthApi implements AuthApi {
  async login(): Promise<Account> {
    const { options } = await requestJson<{ options: PublicKeyCredentialRequestOptionsJSON }>('POST', apiUrl('/auth/login/start'))
    const credential = await ceremony('parseRequestOptionsFromJSON', () =>
      navigator.credentials.get({ publicKey: PublicKeyCredential.parseRequestOptionsFromJSON(options) }),
    )
    return toAccount(await requestJson<WireMe>('POST', apiUrl('/auth/login/finish'), { credential }))
  }

  async logout() {
    await requestJson('POST', apiUrl('/auth/logout'))
  }

  async invite(token: string): Promise<InviteInfo> {
    const wire = await requestJson<WireInvite>('GET', apiUrl(`/invites/${encodeURIComponent(token)}`))
    return { name: wire.name, expiresAt: wire.expires_at }
  }

  async acceptInvite(token: string, name: string): Promise<Account> {
    const base = `/invites/${encodeURIComponent(token)}/register`
    const { options } = await requestJson<{ options: PublicKeyCredentialCreationOptionsJSON }>('POST', apiUrl(`${base}/start`), { name })
    const credential = await ceremony('parseCreationOptionsFromJSON', () =>
      navigator.credentials.create({ publicKey: PublicKeyCredential.parseCreationOptionsFromJSON(options) }),
    )
    return toAccount(await requestJson<WireMe>('POST', apiUrl(`${base}/finish`), { credential }))
  }
}

/** Abbruch im Passkey-Dialog oder fehlende Unterstützung werden zu `unauthorized`, wie ein abgelehnter Login. */
async function ceremony(
  parser: 'parseRequestOptionsFromJSON' | 'parseCreationOptionsFromJSON',
  run: () => Promise<Credential | null>,
) {
  if (typeof PublicKeyCredential === 'undefined' || !(parser in PublicKeyCredential)) {
    throw new ApiError('unauthorized', 'Dieser Browser unterstützt keine Passkeys')
  }
  let credential: Credential | null
  try {
    credential = await run()
  } catch {
    throw new ApiError('unauthorized', 'Passkey abgebrochen')
  }
  if (!(credential instanceof PublicKeyCredential)) throw new ApiError('unauthorized', 'Kein Passkey')
  return credential.toJSON()
}
