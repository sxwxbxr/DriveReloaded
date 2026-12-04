/** 0 → A, 25 → Z, 26 → AA. */
export function columnName(index: number): string {
  let name = ''
  for (let n = index + 1; n > 0; n = Math.floor((n - 1) / 26)) name = String.fromCharCode(65 + ((n - 1) % 26)) + name
  return name
}

/** Mehr Zeilen und Spalten bremsen das Zeichnen; den Rest zeigt der Download. */
const MAX_ROWS = 1000
const MAX_COLUMNS = 200

/** Gekürzte Zeilen, Spaltenzahl und ein Hinweis, falls etwas fehlt. Rechnet nur über die gezeigten Zeilen. */
export function visiblePart<T>(allRows: T[][]): { rows: T[][]; columns: number; note: string | null } {
  const rows = allRows.slice(0, MAX_ROWS)
  const width = rows.reduce((max, row) => Math.max(max, row.length), 0)
  const cut = [
    allRows.length > MAX_ROWS ? `erste ${MAX_ROWS} von ${allRows.length} Zeilen` : '',
    width > MAX_COLUMNS ? `erste ${MAX_COLUMNS} von ${width} Spalten` : '',
  ].filter(Boolean)
  return { rows, columns: Math.min(width, MAX_COLUMNS), note: cut.length ? `Gezeigt: ${cut.join(', ')}` : null }
}
