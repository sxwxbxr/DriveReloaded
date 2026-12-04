import type { AdminApi } from '../AdminApi'
import type { AdminAction, AdminLibrary, LibraryPermission, AdminStatus, ErrorWindow, Invite, NewInvite, Session } from '../adminTypes'
import { ACTIVITY_PAGE_SIZE, ApiError } from '../types'
import { activityFixture } from './fixtures'
import type { MockDriveApi } from './MockDriveApi'
import { LIBRARIES_FIXTURE, STATUS_FIXTURE, USERS_FIXTURE, USAGE_FIXTURE, errorsFixture, sessionsFixture } from './adminFixtures'

const LIBRARY_NAME = /^[A-Za-z0-9._-]{1,32}$/

/** Admin-Daten im Speicher. Aktionen verändern den Zustand so, wie der Server es tun würde. */
export class MockAdminApi implements AdminApi {
  private state: AdminStatus = structuredClone(STATUS_FIXTURE)
  private sessionList: Session[]
  private inviteList: Invite[] = []
  private nextInvite = 1
  private nextLibrary = 1
  private libraryList: AdminLibrary[] = structuredClone(LIBRARIES_FIXTURE)
  private readonly now: () => number
  /** Nur zum Umwandeln eines Ordners nötig; ohne sie scheitert `createLibrary` mit `from`. */
  private readonly drive?: MockDriveApi

  constructor(now: () => number = () => Math.floor(Date.now() / 1000), drive?: MockDriveApi) {
    this.now = now
    this.drive = drive
    this.sessionList = sessionsFixture(now())
  }

  /** Eigene Einträge plus die einer zweiten Person, damit die Spalte Nutzer etwas zeigt. */
  async activity(before?: number) {
    const all = [...activityFixture(this.now()), { id: 4, at: this.now() - 60, user: 'Mia', via: 'session' as const, action: 'upload' as const, path: 'Ferien.jpg', to: null }]
    return all.sort((a, b) => b.id - a.id).filter((a) => before === undefined || a.id < before).slice(0, ACTIVITY_PAGE_SIZE)
  }

  async status() {
    return structuredClone(this.state)
  }

  async errors(window: ErrorWindow) {
    return errorsFixture(window, this.now())
  }

  async usage() {
    return structuredClone(USAGE_FIXTURE)
  }

  async invites() {
    return [...this.inviteList]
  }

  async createInvite({ name, quotaBytes, validHours }: NewInvite) {
    if (!Number.isInteger(validHours) || validHours < 1 || validHours > 720) throw new ApiError('invalid_input', 'Gültigkeit 1 bis 720 h')
    if (quotaBytes !== null && quotaBytes <= 0) throw new ApiError('invalid_input', 'Kontingent muss positiv sein')
    const now = this.now()
    const invite: Invite = { id: `i${this.nextInvite++}`, name, quotaBytes, isAdmin: false, existingAccount: false, createdAt: now, expiresAt: now + validHours * 3600 }
    this.inviteList = [...this.inviteList, invite]
    return { ...invite, url: `https://drive.sweber.dev/einladung/${invite.id}` }
  }

  async revokeInvite(id: string) {
    if (!this.inviteList.some((i) => i.id === id)) throw new ApiError('not_found', 'Einladung fehlt')
    this.inviteList = this.inviteList.filter((i) => i.id !== id)
  }

  async users() {
    return structuredClone(USERS_FIXTURE)
  }

  async libraries() {
    return structuredClone(this.libraryList)
  }

  /** Prüft den Namen wie der Server: 1–32 Zeichen, eindeutig ohne Gross/klein. */
  async createLibrary(name: string, from?: string) {
    if (!LIBRARY_NAME.test(name)) throw new ApiError('invalid_input', 'Ungültiger Name')
    if (this.libraryList.some((l) => l.name.toLowerCase() === name.toLowerCase())) throw new ApiError('conflict', 'Name vergeben')
    if (from !== undefined) {
      if (!this.drive) throw new ApiError('internal', 'Mock ohne Ablage')
      await this.drive.convertToLibrary(from, name)
    }
    const library: AdminLibrary = { id: `l${this.nextLibrary++}`, name, path: `@${name}`, members: [{ user: 'Seya', permission: 'write' }] }
    this.libraryList = [...this.libraryList, library]
    return structuredClone(library)
  }

  async setMember(libraryId: string, user: string, permission: LibraryPermission) {
    const library = this.library(libraryId)
    if (!USERS_FIXTURE.some((u) => u.name === user)) throw new ApiError('not_found', 'Nutzer fehlt')
    library.members = [...library.members.filter((m) => m.user !== user), { user, permission }]
  }

  async removeMember(libraryId: string, user: string) {
    const library = this.library(libraryId)
    if (!library.members.some((m) => m.user === user)) throw new ApiError('not_found', 'Kein Mitglied')
    library.members = library.members.filter((m) => m.user !== user)
  }

  private library(id: string): AdminLibrary {
    const library = this.libraryList.find((l) => l.id === id)
    if (!library) throw new ApiError('not_found', 'Bibliothek fehlt')
    return library
  }

  async sessions() {
    return [...this.sessionList]
  }

  async endSession(id: string) {
    if (!this.sessionList.some((s) => s.id === id)) throw new ApiError('not_found', 'Sitzung fehlt')
    this.sessionList = this.sessionList.filter((s) => s.id !== id)
  }

  async runAction(action: AdminAction) {
    if (action === 'maintenance_on' || action === 'maintenance_off') this.state.maintenance = action === 'maintenance_on'
    if (action === 'smart_short_test') this.state.disk.lastTest = 'Kurztest läuft'
    if (action === 'backup_start') this.state.backup.result = 'running'
    if (action === 'restart_service') this.state.uptimeSecs = 0
  }
}
