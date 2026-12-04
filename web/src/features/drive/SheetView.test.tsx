import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import { columnName } from './sheet'
import { SheetView } from './SheetView'

describe('SheetView', () => {
  it('names columns like Excel', () => {
    expect([0, 25, 26, 701, 702].map(columnName)).toEqual(['A', 'Z', 'AA', 'ZZ', 'AAA'])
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
