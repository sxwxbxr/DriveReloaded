import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { expect, it, vi } from 'vitest'
import { ReplaceDialog } from './ReplaceDialog'

it('passes on the choice for all files', async () => {
  const onChoose = vi.fn()
  render(<ReplaceDialog name="a.txt" onChoose={onChoose} />)
  await userEvent.click(screen.getByLabelText('Für alle weiteren Dateien übernehmen'))
  await userEvent.click(screen.getByRole('button', { name: 'Auslassen' }))
  expect(onChoose).toHaveBeenCalledWith({ choice: 'skip', forAll: true })
})
