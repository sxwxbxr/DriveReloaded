/** Lokale Einstellungen wie Liste/Raster. Fehler (privates Fenster, gesperrter Speicher) werden ignoriert. */
export function readSetting<T extends string>(key: string, allowed: readonly T[], fallback: T): T {
  try {
    const value = localStorage.getItem(key)
    return allowed.includes(value as T) ? (value as T) : fallback
  } catch {
    return fallback
  }
}

export function writeSetting(key: string, value: string): void {
  try {
    localStorage.setItem(key, value)
  } catch {
    // Nur Komfort: ohne Speicher gilt beim nächsten Laden wieder der Standard.
  }
}
