import type { AuthApi, ConsentRequest, InviteInfo } from '../AuthApi'
import type { components, paths } from '../schema.gen'
import type { Account, ApiToken, NewToken, Passkey } from '../types'
import { ApiError, isApiError } from '../types'
import { toAccount } from './HttpDriveApi'
import { apiUrl, requestJson } from './request'

type WireMe = components['schemas']['Me']
type WireToken = components['schemas']['Token']
type WirePasskey = components['schemas']['Passkey']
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
    return { name: wire.name, expiresAt: wire.expires_at, existingAccount: wire.existing_account ?? false }
  }

  async consent(request: ConsentRequest, approve: boolean): Promise<string> {
    const { redirect } = await requestJson<{ redirect: string }>('POST', apiUrl('/oauth/consent'), { ...request, approve })
    return redirect
  }

  async acceptInvite(token: string, name: string | null): Promise<Account> {
    const base = `/invites/${encodeURIComponent(token)}/register`
    const { options } = await requestJson<{ options: PublicKeyCredentialCreationOptionsJSON }>('POST', apiUrl(`${base}/start`), name === null ? {} : { name })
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

  async passkeys(): Promise<Passkey[]> {
    return (await requestJson<WirePasskey[]>('GET', apiUrl('/me/passkeys'))).map(toPasskey)
  }

  addPasskey(name: string): Promise<Passkey> {
    return this.withFreshLogin(async () => {
      const { options } = await requestJson<{ options: PublicKeyCredentialCreationOptionsJSON }>('POST', apiUrl('/me/passkeys/register/start'), { name })
      const credential = await ceremony('parseCreationOptionsFromJSON', () =>
        navigator.credentials.create({ publicKey: PublicKeyCredential.parseCreationOptionsFromJSON(options) }),
      )
      return toPasskey(await requestJson<WirePasskey>('POST', apiUrl('/me/passkeys/register/finish'), { credential }))
    })
  }

  async renamePasskey(id: string, name: string): Promise<Passkey> {
    return toPasskey(await requestJson<WirePasskey>('PATCH', apiUrl(`/me/passkeys/${encodeURIComponent(id)}`), { name }))
  }

  removePasskey(id: string): Promise<void> {
    return this.withFreshLogin(async () => {
      await requestJson('DELETE', apiUrl(`/me/passkeys/${encodeURIComponent(id)}`))
    })
  }

  /** Der Server will für Passkey-Änderungen eine Sitzung unter 5 Minuten: dann neu anmelden und einmal wiederholen. */
  private async withFreshLogin<T>(run: () => Promise<T>): Promise<T> {
    try {
      return await run()
    } catch (error) {
      if (!isApiError(error, 'reauth_required')) throw error
      await this.login()
      return run()
    }
  }
}

function toPasskey(wire: WirePasskey): Passkey {
  return { id: wire.id, name: wire.name, createdAt: wire.created_at }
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
