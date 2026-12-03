import { Link } from 'react-router'
import { folderHref, ROUTES } from '../../app/routes'
import { joinPath, segmentsOf } from '../../shared/lib/paths'
import { Icon } from '../../shared/ui/Icon'
import styles from './PageHeading.module.css'

interface PageHeadingProps {
  title: string
  /** Nur in der Ablage gesetzt: dann wird aus dem Titel ein Pfad mit Links auf die Elternordner. */
  folder?: string
}

/**
 * Bibliotheken (`@Name/…`) und Geteiltes (`~Besitzer/Name/…`) liegen im Pfadraum der Ablage,
 * ihr Pfad beginnt aber beim jeweiligen Bereich. `hidden` Segmente gehören nur zur Adresse.
 */
const AREAS = [
  { prefix: '@', title: 'Bibliotheken', route: ROUTES.libraries, hidden: 0 },
  { prefix: '~', title: 'Geteilt', route: ROUTES.shared, hidden: 1 },
] as const

export function PageHeading({ title, folder = '' }: PageHeadingProps) {
  const all = segmentsOf(folder)
  if (all.length === 0) return <h1 className={styles.title}>{title}</h1>

  const area = AREAS.find((a) => all[0]!.startsWith(a.prefix))
  const root = area ? { title: area.title, href: area.route } : { title, href: folderHref('') }
  const crumbs = all
    .map((name, i) => ({ name: i === 0 && area ? name.slice(area.prefix.length) : name, path: all.slice(0, i + 1).reduce(joinPath, '') }))
    .slice(area?.hidden ?? 0)
  const parents = crumbs.slice(0, -1)
  return (
    <nav aria-label="Pfad" className={styles.trail}>
      <Link to={root.href} className={styles.crumb}>
        {root.title}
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
        <h1 className={styles.title}>{crumbs.at(-1)?.name ?? all.at(-1)}</h1>
      </span>
    </nav>
  )
}
