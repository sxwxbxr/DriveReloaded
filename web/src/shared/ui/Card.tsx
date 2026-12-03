import { useId, type ReactNode } from 'react'
import styles from './Card.module.css'

interface CardProps {
  title: string
  /** Rechts neben dem Titel, z. B. ein Zustand oder eine Umschaltung. */
  aside?: ReactNode
  wide?: boolean
  /** Inhalt lädt noch; für Screenreader. */
  busy?: boolean
  children: ReactNode
}

export function Card({ title, aside, wide, busy, children }: CardProps) {
  const titleId = useId()
  return (
    <section aria-labelledby={titleId} aria-busy={busy || undefined} className={wide ? `${styles.card} ${styles.wide}` : styles.card}>
      <div className={styles.head}>
        <h2 id={titleId} className={styles.title}>
          {title}
        </h2>
        {aside}
      </div>
      {children}
    </section>
  )
}

/** Zweispaltige Liste Bezeichnung → Wert, Werte rechtsbündig mit gleich breiten Ziffern. */
export function Facts({ items }: { items: [label: string, value: ReactNode][] }) {
  return (
    <dl className={styles.facts}>
      {items.map(([label, value]) => (
        <div key={label} className={styles.fact}>
          <dt>{label}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  )
}

export function Badge({ tone, children }: { tone: 'ok' | 'warn'; children: ReactNode }) {
  return <span className={`${styles.badge} ${styles[tone]}`}>{children}</span>
}
