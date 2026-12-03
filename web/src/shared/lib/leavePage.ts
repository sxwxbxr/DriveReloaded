/** Verlässt die Oberfläche Richtung einer fremden Adresse (z. B. OAuth-Rücksprung). Eigene Datei, damit Tests sie ersetzen können. */
export function leavePage(url: string): void {
  window.location.assign(url)
}
