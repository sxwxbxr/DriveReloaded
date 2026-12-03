import { Link } from 'react-router'
import { ROUTES } from '../routes'
import styles from './Logo.module.css'

export function Logo() {
  return (
    <Link to={ROUTES.drive} className={styles.logo}>
      <svg width="32" height="32" viewBox="0 0 32 32" aria-hidden="true">
        <rect width="32" height="32" rx="8" className={styles.mark} />
        <path
          d="M8 12a2 2 0 0 1 2-2h4l2 2h6a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2H10a2 2 0 0 1-2-2z"
          fill="none"
          stroke="#fff"
          strokeWidth="1.8"
          strokeLinejoin="round"
        />
      </svg>
      <span className={styles.name}>DriveReloaded</span>
    </Link>
  )
}
