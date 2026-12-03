import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react'
import { createPortal } from 'react-dom'
import { Icon, type IconName } from './Icon'
import styles from './Menu.module.css'
import { placeMenu, type Point } from './menuPosition'

export interface MenuAction {
  label: string
  icon?: IconName
  danger?: boolean
  onSelect: () => void
}

export type MenuItem = MenuAction | 'separator'

interface MenuProps {
  /** Position im Viewport, an der das Menü aufgeht (Mausposition oder Ecke eines Buttons). */
  anchor: Point
  items: MenuItem[]
  label: string
  onClose: () => void
}

/** Schwebendes Menü für Rechtsklick und Menü-Buttons. Bedienbar mit Pfeiltasten, Esc schliesst. */
export function Menu({ anchor, items, label, onClose }: MenuProps) {
  const ref = useRef<HTMLDivElement>(null)
  const [position, setPosition] = useState<Point>(anchor)

  useLayoutEffect(() => {
    const element = ref.current
    if (!element) return
    const { width, height } = element.getBoundingClientRect()
    setPosition(placeMenu(anchor, { width, height }, { width: window.innerWidth, height: window.innerHeight }))
    menuButtons(element)[0]?.focus()
  }, [anchor])

  useEffect(() => {
    const closeOnOutside = (event: PointerEvent) => {
      if (!ref.current?.contains(event.target as Node)) onClose()
    }
    document.addEventListener('pointerdown', closeOnOutside)
    window.addEventListener('resize', onClose)
    window.addEventListener('blur', onClose)
    return () => {
      document.removeEventListener('pointerdown', closeOnOutside)
      window.removeEventListener('resize', onClose)
      window.removeEventListener('blur', onClose)
    }
  }, [onClose])

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === 'Escape' || event.key === 'Tab') {
      event.preventDefault()
      onClose()
      return
    }
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key]
    if (!step || !ref.current) return
    event.preventDefault()
    const buttons = menuButtons(ref.current)
    const current = buttons.indexOf(document.activeElement as HTMLButtonElement)
    buttons[(current + step + buttons.length) % buttons.length]?.focus()
  }

  return createPortal(
    <div
      ref={ref}
      role="menu"
      aria-label={label}
      className={styles.menu}
      style={{ left: position.x, top: position.y }}
      onKeyDown={onKeyDown}
      onContextMenu={(event) => event.preventDefault()}
    >
      {items.map((item, index) =>
        item === 'separator' ? (
          <div key={`sep-${index}`} role="separator" className={styles.separator} />
        ) : (
          <button
            key={item.label}
            type="button"
            role="menuitem"
            tabIndex={-1}
            className={item.danger ? `${styles.item} ${styles.danger}` : styles.item}
            onClick={() => {
              onClose()
              item.onSelect()
            }}
          >
            {item.icon && <Icon name={item.icon} className={styles.icon} />}
            {item.label}
          </button>
        ),
      )}
    </div>,
    document.body,
  )
}

function menuButtons(root: HTMLElement): HTMLButtonElement[] {
  return [...root.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')]
}
