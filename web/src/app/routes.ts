/** Alle Adressen der Oberfläche an einer Stelle, damit Links und Routen nicht auseinanderlaufen. */
export const ROUTES = {
  drive: '/ablage',
  libraries: '/bibliotheken',
  shared: '/geteilt',
  recent: '/zuletzt',
  favorites: '/favoriten',
  photos: '/fotos',
  vault: '/tresor',
  trash: '/papierkorb',
} as const

export type SectionId = keyof typeof ROUTES

export const ADMIN_ROUTE = '/verwaltung'
export const LOGIN_ROUTE = '/anmelden'
export const OAUTH_CONSENT_ROUTE = '/oauth/zustimmung'
export const ACCESS_ROUTE = '/zugaenge'
export const MY_SHARES_ROUTE = '/freigaben'
export const PROFILE_ROUTE = '/profil'
export const ACTIVITY_ROUTE = '/aktivitaet'
export const SYNC_APP_ROUTE = '/hilfe/computer'
/** Muss zur Einladungs-URL des Servers passen: `/einladung/{token}`. */
export const INVITE_ROUTE = '/einladung/:token'
/** Wohin nach dem Anmelden, als `?weiter=`; nur Pfade dieser Seite. */
export const NEXT_PARAM = 'weiter'

export function loginHref(next: string): string {
  return `${LOGIN_ROUTE}?${new URLSearchParams({ [NEXT_PARAM]: next })}`
}

/**
 * Nur eigene Pfade übernehmen, damit `?weiter=` nicht auf fremde Seiten führt. Aufgelöst wird
 * wie im Browser, so fallen auch Tricks wie `/\\evil.example` (wird zu `//evil.example`) auf.
 */
export function safeNext(next: string | null, origin = window.location.origin): string {
  if (!next) return ROUTES.drive
  try {
    const url = new URL(next, origin)
    return url.origin === origin ? `${url.pathname}${url.search}${url.hash}` : ROUTES.drive
  } catch {
    return ROUTES.drive
  }
}

export function folderHref(path: string): string {
  return path === '' ? ROUTES.drive : `${ROUTES.drive}/${path.split('/').map(encodeURIComponent).join('/')}`
}

/** Liest den Ordnerpfad aus der Adresse, `''` ausserhalb der Ablage oder in ihrer Wurzel. */
export function folderFromPathname(pathname: string): string {
  const prefix = `${ROUTES.drive}/`
  if (!pathname.startsWith(prefix)) return ''
  return pathname
    .slice(prefix.length)
    .split('/')
    .filter(Boolean)
    .map(decodeURIComponent)
    .join('/')
}

export function sectionFromPathname(pathname: string): SectionId | undefined {
  const entries = Object.entries(ROUTES) as [SectionId, string][]
  return entries.find(([, route]) => pathname === route || pathname.startsWith(`${route}/`))?.[0]
}

/** Bereich für die Navigation: Bibliotheken (`@…`) und Geteiltes (`~…`) liegen unter der Ablage. */
export function navSectionFromPathname(pathname: string): SectionId | undefined {
  const section = sectionFromPathname(pathname)
  if (section !== 'drive') return section
  const first = folderFromPathname(pathname)[0]
  return first === '@' ? 'libraries' : first === '~' ? 'shared' : 'drive'
}
