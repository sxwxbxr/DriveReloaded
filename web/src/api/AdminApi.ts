import type { Activity } from './types'
import type { AdminAction, AdminLibrary, AdminUser, LibraryPermission, AdminErrors, AdminStatus, ErrorWindow, Invite, NewInvite, Session, UsageItem } from './adminTypes'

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
  /** GET /admin/users */
  users(): Promise<AdminUser[]>
  /** GET /admin/libraries */
  libraries(): Promise<AdminLibrary[]>
  /** POST /admin/libraries; der anlegende Admin wird Mitglied mit `write`. Mit `from` wird dieser eigene Ordner zur Bibliothek. */
  createLibrary(name: string, from?: string): Promise<AdminLibrary>
  /** PUT /admin/libraries/{id}/members/{user}, `user` ist der Nutzername */
  setMember(libraryId: string, user: string, permission: LibraryPermission): Promise<void>
  /** DELETE /admin/libraries/{id}/members/{user} */
  removeMember(libraryId: string, user: string): Promise<void>
  /** GET /sessions */
  sessions(): Promise<Session[]>
  /** DELETE /sessions/{id} */
  endSession(id: string): Promise<void>
  /** GET /admin/activity, alle Nutzer, neueste zuerst; `before` ist die id des letzten Eintrags */
  activity(before?: number): Promise<Activity[]>
  /** POST /admin/actions/{action} */
  runAction(action: AdminAction): Promise<void>
}
