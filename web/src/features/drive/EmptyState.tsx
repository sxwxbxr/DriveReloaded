import { Icon, type IconName } from '../../shared/ui/Icon'
import styles from './EmptyState.module.css'

/** Leere Ansicht ohne Erklärtext: ein grosses Symbol des Bereichs genügt. */
export function EmptyState({ icon, label }: { icon: IconName; label: string }) {
  return (
    <div className={styles.empty}>
      <Icon name={icon} size={96} strokeWidth={1} label={label} />
    </div>
  )
}
