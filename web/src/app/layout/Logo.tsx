import { Link } from 'react-router'
import { ROUTES } from '../routes'
import styles from './Logo.module.css'

export function Logo() {
  return (
    <Link to={ROUTES.drive} className={styles.logo}>
      <svg width="32" height="32" viewBox="0 0 48 48" aria-hidden="true">
        <rect width="48" height="48" rx="11" className={styles.mark} />
        <path d="M16 21v14h6a11 11 0 0 0 0-22h-1.5" className={styles.stroke} strokeWidth="4.5" />
        <path d="M20.5 7.8 13.75 13 20.5 18.2Z" className={styles.fill} />
      </svg>
      <span className={styles.name}>DriveReloaded</span>
    </Link>
  )
}
