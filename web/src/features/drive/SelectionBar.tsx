import { Button } from '../../shared/ui/Button'
import { Icon } from '../../shared/ui/Icon'
import { IconButton } from '../../shared/ui/IconButton'
import type { MenuItem } from '../../shared/ui/Menu'
import styles from './SelectionBar.module.css'

interface SelectionBarProps {
  count: number
  items: MenuItem[]
  onClear: () => void
}

/** Leiste über der Liste, sobald mehrere Einträge ausgewählt sind; dieselben Befehle wie im Menü. */
export function SelectionBar({ count, items, onClear }: SelectionBarProps) {
  return (
    <div role="toolbar" aria-label="Auswahl" className={styles.bar}>
      <IconButton icon="close" label="Auswahl aufheben" onClick={onClear} />
      <span className={styles.count}>{count} ausgewählt</span>
      {items.map(
        (item) =>
          item !== 'separator' && (
            <Button key={item.label} className={styles.action} onClick={item.onSelect}>
              {item.icon && <Icon name={item.icon} />}
              {item.label}
            </Button>
          ),
      )}
    </div>
  )
}
