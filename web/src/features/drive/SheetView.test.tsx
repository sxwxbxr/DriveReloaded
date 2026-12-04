import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import { columnName, visiblePart } from './sheet'
import { SheetView } from './SheetView'

describe('SheetView', () => {
  it('names columns like Excel', () => {
    expect([0, 25, 26, 701, 702].map(columnName)).toEqual(['A', 'Z', 'AA', 'ZZ', 'AAA'])
  })

  it('limits rows and columns without spreading all rows into Math.max', () => {
    const part = visiblePart([...Array.from({ length: 200_000 }, () => []), Array<null>(16_384).fill(null)])
    expect(part.rows).toHaveLength(1000)
    expect(part.columns).toBe(0)
    expect(part.note).toBe('Gezeigt: erste 1000 von 200001 Zeilen')
    const wide = visiblePart([Array<null>(16_384).fill(null)])
    expect(wide.columns).toBe(200)
    expect(wide.note).toBe('Gezeigt: erste 200 von 16384 Spalten')
    expect(visiblePart([[1, 2]])).toEqual({ rows: [[1, 2]], columns: 2, note: null })
  })

  it('shows values per sheet and switches sheets', async () => {
    render(
      <SheetView
        label="Budget.xlsx"
        sheets={[
          { name: 'Januar', rows: [['Miete', 1500], ['Bezahlt', true]] },
          { name: 'Februar', rows: [['Strom', 80.5]] },
        ]}
      />,
    )
    const table = screen.getByRole('region', { name: 'Budget.xlsx, Blatt Januar' })
    expect(within(table).getByText((1500).toLocaleString('de-CH'))).toBeInTheDocument()
    expect(within(table).getByText('WAHR')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('tab', { name: 'Februar' }))
    expect(screen.getByRole('region', { name: 'Budget.xlsx, Blatt Februar' })).toHaveTextContent('Strom')
  })
})
