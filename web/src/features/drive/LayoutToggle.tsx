import { Icon } from '../../shared/ui/Icon'
import { LAYOUTS, type Layout } from './layout'
import styles from './LayoutToggle.module.css'


const LABELS: Record<Layout, string> = { list: 'Liste', grid: 'Raster' }

export function LayoutToggle({ value, onChange }: { value: Layout; onChange: (layout: Layout) => void }) {
  return (
    <div role="group" aria-label="Ansicht" className={styles.group}>
      {LAYOUTS.map((layout) => (
        <button
          key={layout}
          type="button"
          aria-label={LABELS[layout]}
          title={LABELS[layout]}
          aria-pressed={value === layout}
          className={styles.option}
          onClick={() => onChange(layout)}
        >
          <Icon name={layout} size={18} />
        </button>
      ))}
    </div>
  )
}
