import { Icon } from './Icon'
import styles from './Toast.module.css'

interface ToastProps {
  message: string
  actionLabel?: string
  onAction?: () => void
  onClose: () => void
}

export function Toast({ message, actionLabel, onAction, onClose }: ToastProps) {
  return (
    <div role="status" className={styles.toast}>
      <span>{message}</span>
      {actionLabel && onAction && (
        <button type="button" className={styles.action} onClick={onAction}>
          {actionLabel}
        </button>
      )}
      <button type="button" aria-label="Schliessen" className={styles.close} onClick={onClose}>
        <Icon name="close" size={18} />
      </button>
    </div>
  )
}
