import { useState } from 'react'
import { Navigate, useLocation } from 'react-router'
import { isApiError } from '../../api/types'
import { loginHref, ROUTES } from '../../app/routes'
import type { AdminAction } from '../../api/adminTypes'
import { useAdminApi } from '../../app/AdminApiContext'
import { ActivityList } from '../account/ActivityPage'
import { Logo } from '../../app/layout/Logo'
import { useLoad } from '../../shared/lib/useLoad'
import { Badge, Card } from '../../shared/ui/Card'
import { Toast } from '../../shared/ui/Toast'
import { ActionsCard } from './ActionsCard'
import styles from './AdminPage.module.css'
import { ErrorCards } from './ErrorCards'
import { SessionsCard } from './SessionsCard'
import { InvitesCard } from './InvitesCard'
import { LibrariesCard } from './LibrariesCard'
import { UsageCard } from './UsageCard'
import { BackupCard, DiskCard, SpaceCard, SystemCard, UptimeCard } from './StatusCards'

/** Verwaltung: Zustand von Pi und Platte, Fehler, Sitzungen und Admin-Aktionen. */
export function AdminPage() {
  const api = useAdminApi()
  const [status, reloadStatus] = useLoad(() => api.status(), 'status')
  const [notice, setNotice] = useState<string | null>(null)

  const run = async (action: AdminAction) => {
    try {
      await api.runAction(action)
      setNotice('Gestartet')
    } catch {
      setNotice('Aktion fehlgeschlagen')
    }
    reloadStatus()
  }

  const { pathname } = useLocation()
  if (status.status === 'error' && isApiError(status.error, 'unauthorized')) return <Navigate to={loginHref(pathname)} replace />
  if (status.status === 'error' && isApiError(status.error, 'forbidden')) return <Navigate to={ROUTES.drive} replace />

  const maintenance = status.status === 'ready' && status.data.maintenance

  return (
    <div className={styles.page}>
      <header className={styles.header}>
        <Logo />
        <h1 className={styles.heading}>Verwaltung</h1>
        <div className={styles.end}>{maintenance && <Badge tone="warn">Wartungsmodus</Badge>}</div>
      </header>
      <main className={styles.grid} aria-busy={status.status === 'loading' || undefined}>
        {status.status === 'error' && <p role="alert">Status nicht verfügbar</p>}
        {status.status === 'ready' && (
          <>
            <DiskCard disk={status.data.disk} />
            <SpaceCard disk={status.data.disk} />
            <UptimeCard status={status.data} />
            <SystemCard system={status.data.system} />
            <BackupCard backup={status.data.backup} />
            <ActionsCard maintenance={status.data.maintenance} onRun={run} />
          </>
        )}
        <UsageCard />
        <ErrorCards />
        <SessionsCard />
        <InvitesCard />
        <LibrariesCard />
        <Card title="Aktivität" wide>
          <ActivityList load={(before) => api.activity(before)} showUser />
        </Card>
      </main>
      {notice && <Toast message={notice} onClose={() => setNotice(null)} />}
    </div>
  )
}
