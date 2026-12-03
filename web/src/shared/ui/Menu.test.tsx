import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { Menu } from './Menu'

function setup() {
  const onClose = vi.fn()
  const onRename = vi.fn()
  render(
    <Menu
      anchor={{ x: 40, y: 50 }}
      label="Aktionen"
      onClose={onClose}
      items={[
        { label: 'Herunterladen', onSelect: vi.fn() },
        { label: 'Umbenennen', onSelect: onRename },
        'separator',
        { label: 'In den Papierkorb', onSelect: vi.fn(), danger: true },
      ]}
    />,
  )
  return { onClose, onRename }
}

describe('Menu', () => {
  it('opens at the anchor and focuses the first item', () => {
    setup()
    expect(screen.getByRole('menu')).toHaveStyle({ left: '40px', top: '50px' })
    expect(screen.getByRole('menuitem', { name: 'Herunterladen' })).toHaveFocus()
  })

  it('moves focus with the arrow keys and wraps around', async () => {
    setup()
    await userEvent.keyboard('{ArrowUp}')
    expect(screen.getByRole('menuitem', { name: 'In den Papierkorb' })).toHaveFocus()
    await userEvent.keyboard('{ArrowDown}{ArrowDown}')
    expect(screen.getByRole('menuitem', { name: 'Umbenennen' })).toHaveFocus()
  })

  it('runs the action and closes', async () => {
    const { onClose, onRename } = setup()
    await userEvent.click(screen.getByRole('menuitem', { name: 'Umbenennen' }))
    expect(onRename).toHaveBeenCalledOnce()
    expect(onClose).toHaveBeenCalled()
  })

  it('closes on Escape and on a click outside', async () => {
    const { onClose } = setup()
    await userEvent.keyboard('{Escape}')
    expect(onClose).toHaveBeenCalledTimes(1)
    await userEvent.click(document.body)
    expect(onClose).toHaveBeenCalledTimes(2)
  })
})
