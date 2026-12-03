/** Pfade sind relativ zur Ablage, mit `/` getrennt und ohne führenden `/`. Die Wurzel ist `''`. */

export function joinPath(parent: string, name: string): string {
  return parent === '' ? name : `${parent}/${name}`
}

export function parentOf(path: string): string {
  const cut = path.lastIndexOf('/')
  return cut < 0 ? '' : path.slice(0, cut)
}

export function segmentsOf(path: string): string[] {
  return path === '' ? [] : path.split('/')
}

const FORBIDDEN = /[/\\:]/

/** Gleiche Regeln wie der Server: keine Trennzeichen, keine Sondernamen. */
export function isValidName(name: string): boolean {
  const trimmed = name.trim()
  return trimmed !== '' && trimmed !== '.' && trimmed !== '..' && !FORBIDDEN.test(trimmed)
}

/** Liefert `Name (2).ext`, `Name (3).ext` … bis der Name frei ist, wie beim Wiederherstellen auf dem Server. */
export function freeName(name: string, taken: (candidate: string) => boolean): string {
  if (!taken(name)) return name
  const dot = name.lastIndexOf('.')
  const hasExt = dot > 0
  const stem = hasExt ? name.slice(0, dot) : name
  const ext = hasExt ? name.slice(dot) : ''
  for (let n = 2; ; n++) {
    const candidate = `${stem} (${n})${ext}`
    if (!taken(candidate)) return candidate
  }
}
