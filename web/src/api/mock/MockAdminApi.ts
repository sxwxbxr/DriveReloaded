import type { AdminApi } from '../AdminApi'
import type { AdminAction, AdminStatus, ErrorWindow, Invite, NewInvite, Session } from '../adminTypes'
import { ApiError } from '../types'
import { STATUS_FIXTURE, USAGE_FIXTURE, errorsFixture, sessionsFixture } from './adminFixtures'

/** Admin-Daten im Speicher. Aktionen verändern den Zustand so, wie der Server es tun würde. */
export class MockAdminApi implements AdminApi {
  private state: AdminStatus = structuredClone(STATUS_FIXTURE)
  private sessionList: Session[]
  private inviteList: Invite[] = []
  private nextInvite = 1
  private readonly now: () => number

  constructor(now: () => number = () => Math.floor(Date.now() / 1000)) {
    this.now = now
    this.sessionList = sessionsFixture(now())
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
    const invite: Invite = { id: `i${this.nextInvite++}`, name, quotaBytes, createdAt: now, expiresAt: now + validHours * 3600 }
    this.inviteList = [...this.inviteList, invite]
    return { ...invite, url: `https://drive.sweber.dev/einladung/${invite.id}` }
  }

  async revokeInvite(id: string) {
    if (!this.inviteList.some((i) => i.id === id)) throw new ApiError('not_found', 'Einladung fehlt')
    this.inviteList = this.inviteList.filter((i) => i.id !== id)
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
