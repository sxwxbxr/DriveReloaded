import { useRef, useState } from 'react'
import { Link, useLocation } from 'react-router'
import type { Account } from '../../api/types'
import { navSectionFromPathname } from '../../app/routes'
import { formatBytes, formatPercent } from '../../shared/lib/format'
import { Icon } from '../../shared/ui/Icon'
import { Menu } from '../../shared/ui/Menu'
import type { Point } from '../../shared/ui/menuPosition'
import { SECTIONS } from './sections'
import styles from './Sidebar.module.css'

interface SidebarProps {
  account: Account | null
  onNewFolder: () => void
  onUploadFiles: () => void
  onUploadFolder: () => void
  /** Aus im Tresor, der seine Dateien selbst verschlüsselt hochlädt. */
  showNew: boolean
}

export function Sidebar({ account, onNewFolder, onUploadFiles, onUploadFolder, showNew }: SidebarProps) {
  const newButton = useRef<HTMLButtonElement>(null)
  const [menuAt, setMenuAt] = useState<Point | null>(null)
  const active = navSectionFromPathname(useLocation().pathname)

  const openNewMenu = () => {
    const rect = newButton.current?.getBoundingClientRect()
    if (rect) setMenuAt({ x: rect.left, y: rect.bottom + 6 })
  }

  return (
    <nav aria-label="Bereiche" className={styles.sidebar}>
      {showNew && (
        <button ref={newButton} type="button" className={styles.newButton} aria-haspopup="menu" onClick={openNewMenu}>
          <Icon name="plus" size={22} strokeWidth={2} />
          Neu
        </button>
      )}
      {menuAt && (
        <Menu
          anchor={menuAt}
          label="Neu"
          onClose={() => setMenuAt(null)}
          items={[
            { label: 'Neuer Ordner', icon: 'folderPlus', onSelect: onNewFolder },
            'separator',
            { label: 'Datei hochladen', icon: 'fileUpload', onSelect: onUploadFiles },
            { label: 'Ordner hochladen', icon: 'folderUpload', onSelect: onUploadFolder },
          ]}
        />
      )}

      {SECTIONS.map((section) => (
        <Link key={section.id} to={section.route} className={styles.link} aria-current={section.id === active ? 'page' : undefined}>
          <Icon name={section.icon} />
          {section.title}
        </Link>
      ))}
      {/* Statische Seiten unter public/lernen/, darum ein echter Link statt Router-Link. */}
      <a href="/lernen/" className={styles.link}>
        <Icon name="book" />
        Lernplaner
      </a>

      {account && <StorageMeter account={account} />}
    </nav>
  )
}

function StorageMeter({ account }: { account: Account }) {
  const { usedBytes, quotaBytes } = account
  if (quotaBytes === null) return <div className={styles.storage}>{formatBytes(usedBytes)} belegt</div>
  return (
    <div className={styles.storage}>
      <meter
        className={styles.meter}
        min={0}
        max={quotaBytes}
        value={usedBytes}
        aria-label={`${formatPercent(usedBytes, quotaBytes)} belegt`}
      />
      <span>
        {formatBytes(usedBytes)} von {formatBytes(quotaBytes)}
      </span>
    </div>
  )
}
