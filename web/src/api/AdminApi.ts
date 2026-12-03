import type { AdminAction, AdminErrors, AdminStatus, ErrorWindow, Invite, NewInvite, Session, UsageItem } from './adminTypes'

/** Alles, was die Admin-Seite vom Server braucht. Getrennt von `DriveApi`, nur für Admins. */
export interface AdminApi {
  /** GET /admin/status */
  status(): Promise<AdminStatus>
  /** GET /admin/errors */
  errors(window: ErrorWindow): Promise<AdminErrors>
  /** GET /admin/usage, grösste zuerst */
  usage(): Promise<UsageItem[]>
  /** GET /admin/invites */
  invites(): Promise<Invite[]>
  /** POST /admin/invites; der Link kommt nur hier und nur einmal */
  createInvite(invite: NewInvite): Promise<Invite & { url: string }>
  /** DELETE /admin/invites/{id} */
  revokeInvite(id: string): Promise<void>
  /** GET /sessions */
  sessions(): Promise<Session[]>
  /** DELETE /sessions/{id} */
  endSession(id: string): Promise<void>
  /** POST /admin/actions/{action} */
  runAction(action: AdminAction): Promise<void>
}
