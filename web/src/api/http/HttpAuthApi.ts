import type { AuthApi, ConsentRequest, InviteInfo } from '../AuthApi'
import type { components, paths } from '../schema.gen'
import type { Account, ApiToken, NewToken } from '../types'
import { ApiError } from '../types'
import { toAccount } from './HttpDriveApi'
import { apiUrl, requestJson } from './request'

type WireMe = components['schemas']['Me']
type WireToken = components['schemas']['Token']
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

  async consent(request: ConsentRequest, approve: boolean): Promise<string> {
    const { redirect } = await requestJson<{ redirect: string }>('POST', apiUrl('/oauth/consent'), { ...request, approve })
    return redirect
  }

  async acceptInvite(token: string, name: string): Promise<Account> {
    const base = `/invites/${encodeURIComponent(token)}/register`
    const { options } = await requestJson<{ options: PublicKeyCredentialCreationOptionsJSON }>('POST', apiUrl(`${base}/start`), { name })
    const credential = await ceremony('parseCreationOptionsFromJSON', () =>
      navigator.credentials.create({ publicKey: PublicKeyCredential.parseCreationOptionsFromJSON(options) }),
    )
    return toAccount(await requestJson<WireMe>('POST', apiUrl(`${base}/finish`), { credential }))
  }

  async tokens(): Promise<ApiToken[]> {
    return (await requestJson<WireToken[]>('GET', apiUrl('/tokens'))).map(toToken)
  }

  async createToken(token: NewToken) {
    const created = await requestJson<WireToken & { secret: string }>('POST', apiUrl('/tokens'), token)
    return { token: toToken(created), secret: created.secret }
  }

  async revokeToken(id: string) {
    await requestJson('DELETE', apiUrl(`/tokens/${encodeURIComponent(id)}`))
  }
}

function toToken(wire: WireToken): ApiToken {
  return {
    id: wire.id,
    name: wire.name,
    kind: wire.kind,
    scope: wire.scope,
    createdAt: wire.created_at,
    lastUsedAt: wire.last_used_at ?? null,
    expiresAt: wire.expires_at ?? null,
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
