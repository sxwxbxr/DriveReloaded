import { useState } from 'react'
import type { Sheet, SheetCell } from './preview'
import { columnName } from './sheet'
import styles from './SheetView.module.css'

/** Mehr Zeilen bremsen das Zeichnen; den Rest zeigt der Download. */
const MAX_ROWS = 1000

/** Tabelle mit Blatt-Reitern, Spaltenbuchstaben und Zeilennummern wie in Excel. */
export function SheetView({ sheets, label }: { sheets: Sheet[]; label: string }) {
  const [index, setIndex] = useState(0)
  const sheet = sheets[index]
  if (!sheet) return null
  const columns = Math.max(0, ...sheet.rows.map((row) => row.length))
  const rows = sheet.rows.slice(0, MAX_ROWS)

  return (
    <div className={styles.sheet}>
      <div className={styles.scroller} tabIndex={0} role="region" aria-label={`${label}, Blatt ${sheet.name}`}>
        <table className={styles.table}>
          <thead>
            <tr>
              <th />
              {Array.from({ length: columns }, (_, c) => (
                <th key={c} scope="col">
                  {columnName(c)}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row, r) => (
              <tr key={r}>
                <th scope="row">{r + 1}</th>
                {Array.from({ length: columns }, (_, c) => (
                  <td key={c} className={typeof row[c] === 'number' ? styles.number : undefined}>
                    {formatCell(row[c] ?? null)}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
        {sheet.rows.length > MAX_ROWS && <p className={styles.more}>Erste {MAX_ROWS} von {sheet.rows.length} Zeilen</p>}
      </div>
      {sheets.length > 1 && (
        <div role="tablist" aria-label="Blätter" className={styles.tabs}>
          {sheets.map((s, i) => (
            <button key={s.name} type="button" role="tab" aria-selected={i === index} className={styles.tab} onClick={() => setIndex(i)}>
              {s.name}
            </button>
          ))}
        </div>
      )}
    </div>
  )
}

function formatCell(value: SheetCell): string {
  if (value === null) return ''
  if (value instanceof Date) return value.toLocaleDateString('de-CH')
  if (typeof value === 'number') return value.toLocaleString('de-CH')
  if (typeof value === 'boolean') return value ? 'WAHR' : 'FALSCH'
  return value
}
