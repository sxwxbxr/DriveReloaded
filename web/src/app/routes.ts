/** Alle Adressen der Oberfläche an einer Stelle, damit Links und Routen nicht auseinanderlaufen. */
export const ROUTES = {
  drive: '/ablage',
  libraries: '/bibliotheken',
  shared: '/geteilt',
  recent: '/zuletzt',
  vault: '/tresor',
  trash: '/papierkorb',
} as const

export type SectionId = keyof typeof ROUTES

export const ADMIN_ROUTE = '/verwaltung'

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
