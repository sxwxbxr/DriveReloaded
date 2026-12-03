import { useEffect, useRef, useState } from 'react'
import { NavLink } from 'react-router'
import type { Account } from '../../api/types'
import { useApi } from '../../app/ApiContext'
import { formatBytes, formatPercent } from '../../shared/lib/format'
import { Icon } from '../../shared/ui/Icon'
import { Menu } from '../../shared/ui/Menu'
import type { Point } from '../../shared/ui/menuPosition'
import { SECTIONS } from './sections'
import styles from './Sidebar.module.css'

interface SidebarProps {
  revision: number
  onNewFolder: () => void
  onUploadFiles: () => void
  onUploadFolder: () => void
}

export function Sidebar({ revision, onNewFolder, onUploadFiles, onUploadFolder }: SidebarProps) {
  const newButton = useRef<HTMLButtonElement>(null)
  const [menuAt, setMenuAt] = useState<Point | null>(null)

  const openNewMenu = () => {
    const rect = newButton.current?.getBoundingClientRect()
    if (rect) setMenuAt({ x: rect.left, y: rect.bottom + 6 })
  }

  return (
    <nav aria-label="Bereiche" className={styles.sidebar}>
      <button ref={newButton} type="button" className={styles.newButton} aria-haspopup="menu" onClick={openNewMenu}>
        <Icon name="plus" size={22} strokeWidth={2} />
        Neu
      </button>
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
        <NavLink key={section.id} to={section.route} className={styles.link}>
          <Icon name={section.icon} />
          {section.title}
        </NavLink>
      ))}

      <StorageMeter revision={revision} />
    </nav>
  )
}

function StorageMeter({ revision }: { revision: number }) {
  const api = useApi()
  const [account, setAccount] = useState<Account | null>(null)

  useEffect(() => {
    let current = true
    api
      .me()
      .then((value) => current && setAccount(value))
      .catch(() => current && setAccount(null))
    return () => {
      current = false
    }
  }, [api, revision])

  if (!account) return null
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
