import type { AdminAction, AdminErrors, AdminStatus, ErrorWindow, Session, UsageItem } from './adminTypes'

/** Alles, was die Admin-Seite vom Server braucht. Getrennt von `DriveApi`, nur für Admins. */
export interface AdminApi {
  /** GET /admin/status */
  status(): Promise<AdminStatus>
  /** GET /admin/errors */
  errors(window: ErrorWindow): Promise<AdminErrors>
  /** GET /admin/usage, grösste zuerst */
  usage(): Promise<UsageItem[]>
  /** GET /sessions */
  sessions(): Promise<Session[]>
  /** DELETE /sessions/{id} */
  endSession(id: string): Promise<void>
  /** POST /admin/actions/{action} */
  runAction(action: AdminAction): Promise<void>
}
