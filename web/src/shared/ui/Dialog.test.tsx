import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { Button } from './Button'
import { Dialog } from './Dialog'

describe('Dialog', () => {
  it('keeps Tab and Shift+Tab inside the dialog', async () => {
    render(
      <>
        <button type="button">Dahinter</button>
        <Dialog title="Frage" onClose={vi.fn()}>
          <Button>Abbrechen</Button>
          <Button>OK</Button>
        </Dialog>
      </>,
    )
    expect(screen.getByRole('button', { name: 'Abbrechen' })).toHaveFocus()
    await userEvent.tab()
    expect(screen.getByRole('button', { name: 'OK' })).toHaveFocus()
    await userEvent.tab()
    expect(screen.getByRole('button', { name: 'Abbrechen' })).toHaveFocus()
    await userEvent.tab({ shift: true })
    expect(screen.getByRole('button', { name: 'OK' })).toHaveFocus()
  })

  it('wraps focus past elements made focusable with tabindex', async () => {
    render(
      <Dialog title="Frage" onClose={vi.fn()}>
        <Button>OK</Button>
        <div tabIndex={0}>Liste</div>
      </Dialog>,
    )
    await userEvent.tab()
    expect(screen.getByText('Liste')).toHaveFocus()
    await userEvent.tab()
    expect(screen.getByRole('button', { name: 'OK' })).toHaveFocus()
  })

  it('closes on Escape', async () => {
    const onClose = vi.fn()
    render(<Dialog title="Frage" onClose={onClose}><Button>OK</Button></Dialog>)
    await userEvent.keyboard('{Escape}')
    expect(onClose).toHaveBeenCalled()
  })
})
