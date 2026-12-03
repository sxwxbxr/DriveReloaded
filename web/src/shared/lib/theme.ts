export type Theme = 'light' | 'dark' | 'system'

const KEY = 'theme'

/** Gespeicherte Wahl; `system`, wenn nichts oder Unlesbares gespeichert ist oder der Speicher gesperrt ist. */
export function storedTheme(): Theme {
  try {
    const value = localStorage.getItem(KEY)
    return value === 'light' || value === 'dark' ? value : 'system'
  } catch {
    return 'system'
  }
}

/** Setzt `data-theme` auf <html>; ohne Attribut folgen die Farben dem System (siehe tokens.css). */
export function applyTheme(theme: Theme): void {
  if (theme === 'system') delete document.documentElement.dataset.theme
  else document.documentElement.dataset.theme = theme
}

export function saveTheme(theme: Theme): void {
  applyTheme(theme)
  try {
    if (theme === 'system') localStorage.removeItem(KEY)
    else localStorage.setItem(KEY, theme)
  } catch {
    // Ohne Speicher gilt die Wahl nur bis zum Neuladen.
  }
}
