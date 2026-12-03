import { Link } from 'react-router'
import { folderHref } from '../../app/routes'
import { joinPath, segmentsOf } from '../../shared/lib/paths'
import { Icon } from '../../shared/ui/Icon'
import styles from './PageHeading.module.css'

interface PageHeadingProps {
  title: string
  /** Nur in der Ablage gesetzt: dann wird aus dem Titel ein Pfad mit Links auf die Elternordner. */
  folder?: string
}

export function PageHeading({ title, folder = '' }: PageHeadingProps) {
  const segments = segmentsOf(folder)
  if (segments.length === 0) return <h1 className={styles.title}>{title}</h1>

  const parents = segments.slice(0, -1).map((name, i) => ({ name, path: segments.slice(0, i + 1).reduce(joinPath, '') }))
  return (
    <nav aria-label="Pfad" className={styles.trail}>
      <Link to={folderHref('')} className={styles.crumb}>
        {title}
      </Link>
      {parents.map((parent) => (
        <span key={parent.path} className={styles.step}>
          <Icon name="chevronRight" size={18} />
          <Link to={folderHref(parent.path)} className={styles.crumb}>
            {parent.name}
          </Link>
        </span>
      ))}
      <span className={styles.step}>
        <Icon name="chevronRight" size={18} />
        <h1 className={styles.title}>{segments.at(-1)}</h1>
      </span>
    </nav>
  )
}
