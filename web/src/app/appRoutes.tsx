import { Navigate, type RouteObject } from 'react-router'
import { AccessPage } from '../features/account/AccessPage'
import { ActivityPage } from '../features/account/ActivityPage'
import { SyncAppPage } from '../features/help/SyncAppPage'
import { MySharesPage } from '../features/account/MySharesPage'
import { ProfilePage } from '../features/account/ProfilePage'
import { AdminPage } from '../features/admin/AdminPage'
import { InvitePage } from '../features/auth/InvitePage'
import { ConsentPage } from '../features/auth/ConsentPage'
import { LoginPage } from '../features/auth/LoginPage'
import { DriveLayout } from '../features/drive/DriveLayout'
import { DrivePage } from '../features/drive/DrivePage'
import { SECTIONS } from '../features/drive/sections'
import { VaultPage } from '../features/vault/VaultPage'
import { ACCESS_ROUTE, ACTIVITY_ROUTE, ADMIN_ROUTE, INVITE_ROUTE, LOGIN_ROUTE, MY_SHARES_ROUTE, OAUTH_CONSENT_ROUTE, PROFILE_ROUTE, ROUTES, SYNC_APP_ROUTE, type SectionId } from './routes'

/** Routentabelle, getrennt von <App>, damit Tests sie mit einem Memory-Router nutzen können. */
export function appRoutes(): RouteObject[] {
  return [
    { index: true, element: <Navigate to={ROUTES.drive} replace /> },
    {
      element: <DriveLayout />,
      children: [
        ...SECTIONS.map(({ id, route }) => ({
          // Nur die Ablage hat Unterordner in der Adresse.
          path: id === 'drive' ? `${route}/*` : route,
          element: id === 'vault' ? <VaultPage /> : <DrivePage key={id} sectionId={id as SectionId} />,
        })),
        { path: ACCESS_ROUTE, element: <AccessPage /> },
        { path: MY_SHARES_ROUTE, element: <MySharesPage /> },
        { path: ACTIVITY_ROUTE, element: <ActivityPage /> },
        { path: PROFILE_ROUTE, element: <ProfilePage /> },
        { path: SYNC_APP_ROUTE, element: <SyncAppPage /> },
      ],
    },
    { path: ADMIN_ROUTE, element: <AdminPage /> },
    { path: LOGIN_ROUTE, element: <LoginPage /> },
    { path: INVITE_ROUTE, element: <InvitePage /> },
    { path: OAUTH_CONSENT_ROUTE, element: <ConsentPage /> },
    { path: '*', element: <Navigate to={ROUTES.drive} replace /> },
  ]
}
