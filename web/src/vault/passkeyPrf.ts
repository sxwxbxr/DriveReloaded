/** Passkey ohne PRF-Erweiterung (ältere Browser, manche Passwortmanager): hier geht nur Passphrase. */
export class PrfUnsupportedError extends Error {
  constructor() {
    super('Dieser Passkey kann den Tresor nicht entsperren')
    this.name = 'PrfUnsupportedError'
  }
}

export interface PasskeyPrfTarget {
  credentialId: Uint8Array
  prfSalt: Uint8Array
}

/**
 * Fragt einen Passkey nach seiner PRF-Ausgabe (WebAuthn `prf`). Mit `targets` nur diese Passkeys,
 * je mit eigenem Salz; ohne darf der Nutzer jeden Passkey dieser Seite wählen (`newSalt`).
 * Die Challenge prüft niemand: Es geht nur um die PRF-Ausgabe, nicht um eine Anmeldung.
 */
export async function passkeyPrf(targets: PasskeyPrfTarget[], newSalt?: Uint8Array): Promise<{ credentialId: Uint8Array; output: Uint8Array }> {
  const prf = newSalt
    ? { eval: { first: newSalt as BufferSource } }
    : { evalByCredential: Object.fromEntries(targets.map((t) => [toBase64Url(t.credentialId), { first: t.prfSalt as BufferSource }])) }
  const credential = (await navigator.credentials.get({
    publicKey: {
      challenge: crypto.getRandomValues(new Uint8Array(32)),
      allowCredentials: targets.map((t) => ({ type: 'public-key' as const, id: t.credentialId as BufferSource })),
      userVerification: 'required',
      extensions: { prf },
    },
  })) as PublicKeyCredential | null
  if (!credential) throw new DOMException('Abgebrochen', 'NotAllowedError')
  const first = credential.getClientExtensionResults().prf?.results?.first
  if (!first) throw new PrfUnsupportedError()
  return { credentialId: new Uint8Array(credential.rawId), output: new Uint8Array(first as ArrayBuffer) }
}

export function toBase64Url(bytes: Uint8Array): string {
  let binary = ''
  for (const byte of bytes) binary += String.fromCharCode(byte)
  return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}
